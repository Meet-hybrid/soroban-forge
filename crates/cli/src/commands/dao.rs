use crate::cli::{DaoArgs, DaoCommand, DaoStatusArgs};
use crate::commands::process::{ensure_success, CommandOutput};
use anyhow::{anyhow, bail, Context, Result};
use serde::Serialize;
use serde_json::Value as JsonValue;
use std::fmt::Write as _;
use std::io;
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DaoProposalStatus {
    pub proposal_id: u64,
    pub state: String,
    pub for_votes: i128,
    pub against_votes: i128,
    pub is_executable: bool,
    pub is_retryable: bool,
    pub voting_ends: u64,
    pub quorum_bps: u32,
}

pub fn run(args: DaoArgs) -> Result<()> {
    match args.command {
        DaoCommand::Status(args) => {
            let rendered = status_with(&args, |command| {
                command.output().map(CommandOutput::from_output)
            })?;
            print!("{rendered}");
        }
    }
    Ok(())
}

fn status_with<F>(args: &DaoStatusArgs, mut execute: F) -> Result<String>
where
    F: FnMut(&mut Command) -> io::Result<CommandOutput>,
{
    let mut query = |method: &str| -> Result<String> {
        let mut command = view_command(args, method)?;
        let output = execute(&mut command).context("failed to run stellar contract invoke")?;
        ensure_success("dao status", &output)?;
        Ok(output.stdout)
    };
    // The quorum is fixed per proposal and only the policy view returns it.
    let status = query("get_proposal_status")?;
    let policy = query("get_proposal_policy")?;
    let status = parse_status(args.id, &status, &policy)?;
    if args.json {
        let mut out = serde_json::to_string_pretty(&status)?;
        out.push('\n');
        Ok(out)
    } else {
        Ok(format_status(&status))
    }
}

fn view_command(args: &DaoStatusArgs, method: &str) -> Result<Command> {
    let network = crate::network_profiles::resolve_network(
        args.network.as_deref(),
        args.network_profile.as_deref(),
        args.rpc_url.as_deref(),
        args.network_passphrase.as_deref(),
    )?;
    let mut command = Command::new("stellar");
    command
        .arg("contract")
        .arg("invoke")
        .arg("--id")
        .arg(&args.contract)
        .arg("--send")
        .arg("no")
        .arg("--source-account")
        .arg(&args.source_account)
        .arg("--network")
        .arg(&network.name);
    if let Some(rpc_url) = network.rpc_url {
        command.arg("--rpc-url").arg(rpc_url);
    }
    if let Some(passphrase) = network.network_passphrase {
        command.arg("--network-passphrase").arg(passphrase);
    }
    command
        .arg("--")
        .arg(method)
        .arg("--proposal_id")
        .arg(args.id.to_string());
    Ok(command)
}

fn parse_i128_field(
    obj: &serde_json::Map<String, JsonValue>,
    keys: &[&str],
    default: i128,
) -> Result<i128> {
    for key in keys {
        if let Some(val) = obj.get(*key) {
            if let Some(n) = val.as_i64() {
                return Ok(i128::from(n));
            }
            if let Some(num) = val.as_number() {
                if let Ok(parsed) = num.to_string().parse::<i128>() {
                    return Ok(parsed);
                }
            }
            if let Some(s) = val.as_str() {
                return s
                    .parse::<i128>()
                    .with_context(|| format!("invalid integer for {key}"));
            }
        }
    }
    Ok(default)
}

fn parse_u64_field(
    obj: &serde_json::Map<String, JsonValue>,
    keys: &[&str],
    default: u64,
) -> Result<u64> {
    for key in keys {
        if let Some(val) = obj.get(*key) {
            if let Some(n) = val.as_u64() {
                return Ok(n);
            }
            if let Some(s) = val.as_str() {
                return s
                    .parse::<u64>()
                    .with_context(|| format!("invalid unsigned integer for {key}"));
            }
        }
    }
    Ok(default)
}

fn parse_bool_field(obj: &serde_json::Map<String, JsonValue>, keys: &[&str]) -> bool {
    keys.iter()
        .find_map(|key| obj.get(*key).and_then(|v| v.as_bool()))
        .unwrap_or(false)
}

fn parse_object(what: &str, stdout: &str) -> Result<serde_json::Map<String, JsonValue>> {
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        bail!("stellar returned an empty {what} response");
    }
    match serde_json::from_str(trimmed)
        .with_context(|| format!("stellar {what} response is not valid JSON"))?
    {
        JsonValue::Object(obj) => Ok(obj),
        _ => bail!("stellar {what} response must be a JSON object"),
    }
}

fn parse_quorum_bps(policy: &str) -> Result<u32> {
    parse_object("dao policy", policy)?
        .get("quorum_bps")
        .and_then(JsonValue::as_u64)
        .and_then(|bps| u32::try_from(bps).ok())
        .ok_or_else(|| anyhow!("stellar dao policy response has no valid quorum_bps"))
}

pub(crate) fn parse_status(
    fallback_id: u64,
    status: &str,
    policy: &str,
) -> Result<DaoProposalStatus> {
    let obj = &parse_object("dao status", status)?;
    let quorum_bps = parse_quorum_bps(policy)?;

    let proposal_id = parse_u64_field(obj, &["proposal_id"], fallback_id)?;
    let state = obj
        .get("state")
        .or_else(|| obj.get("status"))
        .and_then(|v| v.as_str())
        .unwrap_or("Unknown")
        .to_string();
    let for_votes = parse_i128_field(obj, &["for_votes", "votes_for"], 0)?;
    let against_votes = parse_i128_field(obj, &["against_votes", "votes_against"], 0)?;
    let is_executable = parse_bool_field(obj, &["is_executable", "executable"]);
    let is_retryable = parse_bool_field(obj, &["is_retryable", "retryable"]);
    let voting_ends = parse_u64_field(obj, &["voting_ends"], 0)?;

    Ok(DaoProposalStatus {
        proposal_id,
        state,
        for_votes,
        against_votes,
        is_executable,
        is_retryable,
        voting_ends,
        quorum_bps,
    })
}

pub(crate) fn format_status(status: &DaoProposalStatus) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Proposal #{}: {}", status.proposal_id, status.state);
    let _ = writeln!(
        out,
        "Votes: for={}, against={}",
        status.for_votes, status.against_votes
    );
    let _ = writeln!(
        out,
        "Quorum: {} bps ({}.{:02}%)",
        status.quorum_bps,
        status.quorum_bps / 100,
        status.quorum_bps % 100
    );
    let _ = writeln!(
        out,
        "Executable: {}",
        if status.is_executable { "yes" } else { "no" }
    );
    let _ = writeln!(out, "Retryable: {}", status.is_retryable);
    let _ = writeln!(out, "Voting ends: {}", status.voting_ends);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACTIVE: &str = include_str!("../../fixtures/dao/status-active.json");
    const EXECUTABLE: &str = include_str!("../../fixtures/dao/status-executable.json");
    const POLICY: &str = include_str!("../../fixtures/dao/policy.json");

    fn args(id: u64, json: bool) -> DaoStatusArgs {
        DaoStatusArgs {
            contract: "CB2CERPP2KVDRJWVUATATMEXDX4QSGYCQFE7WVZDMNWCI6UK4B2H37N7".to_string(),
            id,
            network: Some("testnet".to_string()),
            network_profile: None,
            rpc_url: None,
            network_passphrase: None,
            source_account: "GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF".to_string(),
            json,
        }
    }

    /// Answer each view with its own fixture and record the methods called.
    fn run_status(args: &DaoStatusArgs, status: &str, methods: &mut Vec<String>) -> Result<String> {
        status_with(args, |command| {
            let argv: Vec<String> = command
                .get_args()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect();
            assert!(argv.windows(2).any(|pair| pair == ["--send", "no"]));
            let split = argv.iter().position(|arg| arg == "--").unwrap();
            assert_eq!(
                argv[split + 2..],
                ["--proposal_id".to_string(), args.id.to_string()]
            );
            let method = argv[split + 1].clone();
            let stdout = match method.as_str() {
                "get_proposal_status" => status,
                "get_proposal_policy" => POLICY,
                other => panic!("unexpected method {other}"),
            };
            methods.push(method);
            Ok(CommandOutput {
                success: true,
                stdout: stdout.to_string(),
                stderr: String::new(),
            })
        })
    }

    #[test]
    fn prints_status_votes_quorum_and_readiness() {
        let mut methods = Vec::new();
        let rendered = run_status(&args(1, false), EXECUTABLE, &mut methods).unwrap();
        assert_eq!(methods, ["get_proposal_status", "get_proposal_policy"]);
        assert_eq!(
            rendered,
            "Proposal #1: Succeeded\n\
             Votes: for=5000000, against=1000000\n\
             Quorum: 6000 bps (60.00%)\n\
             Executable: yes\n\
             Retryable: true\n\
             Voting ends: 0\n"
        );
    }

    #[test]
    fn active_proposal_is_not_executable() {
        let rendered = run_status(&args(2, false), ACTIVE, &mut Vec::new()).unwrap();
        assert!(rendered.contains("Proposal #2: Active"));
        assert!(rendered.contains("Executable: no"));
        assert!(rendered.contains("Voting ends: 1736000000"));
    }

    #[test]
    fn json_output_includes_the_quorum() {
        let rendered = run_status(&args(2, true), ACTIVE, &mut Vec::new()).unwrap();
        let value: JsonValue = serde_json::from_str(&rendered).unwrap();
        assert_eq!(value["quorum_bps"], 6000);
        assert_eq!(value["for_votes"], 2_500_000);
    }

    #[test]
    fn a_policy_without_a_quorum_is_an_error() {
        let error = parse_status(1, EXECUTABLE, "{}").unwrap_err();
        assert!(error.to_string().contains("quorum_bps"));
    }
}
