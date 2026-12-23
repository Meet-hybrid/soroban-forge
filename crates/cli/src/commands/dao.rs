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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quorum: Option<i128>,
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

fn status_with<F>(args: &DaoStatusArgs, execute: F) -> Result<String>
where
    F: FnOnce(&mut Command) -> io::Result<CommandOutput>,
{
    let mut command = status_command(args)?;
    let output = execute(&mut command).context("failed to run stellar contract invoke")?;
    ensure_success("dao status", &output)?;
    let status = parse_status(args.id, &output.stdout)?;
    if args.json {
        let mut out = serde_json::to_string_pretty(&status)?;
        out.push('\n');
        Ok(out)
    } else {
        Ok(format_status(&status))
    }
}

fn status_command(args: &DaoStatusArgs) -> Result<Command> {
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
        .arg("get_proposal_status")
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

pub(crate) fn parse_status(fallback_id: u64, stdout: &str) -> Result<DaoProposalStatus> {
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        bail!("stellar returned an empty dao status response");
    }
    let value: JsonValue =
        serde_json::from_str(trimmed).context("stellar dao status response is not valid JSON")?;
    let obj = value
        .as_object()
        .ok_or_else(|| anyhow!("stellar dao status response must be a JSON object"))?;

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
    let quorum = match obj.get("quorum") {
        Some(val) if !val.is_null() => Some(parse_i128_field(obj, &["quorum"], 0)?),
        _ => None,
    };

    Ok(DaoProposalStatus {
        proposal_id,
        state,
        for_votes,
        against_votes,
        is_executable,
        is_retryable,
        voting_ends,
        quorum,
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
    if let Some(quorum) = status.quorum {
        let _ = writeln!(out, "Quorum: {quorum}");
    }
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

    #[test]
    fn formats_executable_fixture() {
        let fixture = include_str!("../../fixtures/dao/status-executable.json");
        let parsed = parse_status(1, fixture).expect("fixture should parse");
        let rendered = format_status(&parsed);

        assert_eq!(parsed.proposal_id, 1);
        assert_eq!(parsed.state, "Succeeded");
        assert!(parsed.is_executable);
        assert!(rendered.contains("Proposal #1: Succeeded"));
        assert!(rendered.contains("Votes: for=5000000, against=1000000"));
        assert!(rendered.contains("Executable: yes"));
    }

    #[test]
    fn formats_active_fixture_with_injected_runner() {
        let fixture = include_str!("../../fixtures/dao/status-active.json");
        let args = DaoStatusArgs {
            contract: "CB2CERPP2KVDRJWVUATATMEXDX4QSGYCQFE7WVZDMNWCI6UK4B2H37N7".to_string(),
            id: 2,
            network: Some("testnet".to_string()),
            network_profile: None,
            rpc_url: None,
            network_passphrase: None,
            source_account: "GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF".to_string(),
            json: false,
        };

        let rendered = status_with(&args, |cmd| {
            let argv: Vec<String> = cmd
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            assert!(argv.contains(&"get_proposal_status".to_string()));
            assert!(argv.contains(&"--send".to_string()));
            assert!(argv.contains(&"no".to_string()));
            Ok(CommandOutput {
                success: true,
                stdout: fixture.to_string(),
                stderr: String::new(),
            })
        })
        .expect("runner should succeed");

        assert!(rendered.contains("Proposal #2: Active"));
        assert!(rendered.contains("Executable: no"));
    }
}
