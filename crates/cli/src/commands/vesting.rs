use crate::cli::{VestingArgs, VestingCommand, VestingListArgs, VestingShowArgs};
use crate::commands::process::{ensure_success, CommandOutput};
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value as JsonValue};
use std::fmt::Write as _;
use std::io;
use std::process::Command;

#[derive(Debug, Clone)]
struct RpcContext<'a> {
    contract: &'a str,
    network: Option<&'a str>,
    network_profile: Option<&'a str>,
    rpc_url: Option<&'a str>,
    network_passphrase: Option<&'a str>,
    source_account: &'a str,
}

pub fn run(args: VestingArgs) -> Result<()> {
    let runner = |command: &mut Command| command.output().map(CommandOutput::from_output);
    let rendered = match args.command {
        VestingCommand::Show(a) => show_with(&a, runner)?,
        VestingCommand::List(a) => list_with(&a, runner)?,
    };
    print!("{rendered}");
    Ok(())
}

fn build_invoke_command(
    ctx: &RpcContext<'_>,
    method: &str,
    extra_args: &[&str],
) -> Result<Command> {
    let network = crate::network_profiles::resolve_network(
        ctx.network,
        ctx.network_profile,
        ctx.rpc_url,
        ctx.network_passphrase,
    )?;
    let mut command = Command::new("stellar");
    command
        .arg("contract")
        .arg("invoke")
        .arg("--id")
        .arg(ctx.contract)
        .arg("--send")
        .arg("no")
        .arg("--source-account")
        .arg(ctx.source_account)
        .arg("--network")
        .arg(&network.name);
    if let Some(rpc_url) = network.rpc_url {
        command.arg("--rpc-url").arg(rpc_url);
    }
    if let Some(passphrase) = network.network_passphrase {
        command.arg("--network-passphrase").arg(passphrase);
    }
    command.arg("--").arg(method);
    for arg in extra_args {
        command.arg(arg);
    }
    Ok(command)
}

fn invoke_json<F>(
    ctx: &RpcContext<'_>,
    label: &str,
    method: &str,
    extra_args: &[&str],
    execute: &mut F,
) -> Result<JsonValue>
where
    F: FnMut(&mut Command) -> io::Result<CommandOutput>,
{
    let mut command = build_invoke_command(ctx, method, extra_args)?;
    let output = execute(&mut command).context("failed to run stellar contract invoke")?;
    ensure_success(label, &output)?;
    let trimmed = output.stdout.trim();
    if trimmed.is_empty() {
        bail!("{label} returned an empty response");
    }
    serde_json::from_str(trimmed).with_context(|| format!("{label} response is not valid JSON"))
}

fn parse_i128(value: &JsonValue, label: &str) -> Result<i128> {
    if let Some(n) = value.as_i64() {
        return Ok(i128::from(n));
    }
    if let Some(n) = value.as_u64() {
        return Ok(i128::from(n));
    }
    if let Some(s) = value.as_str() {
        return s
            .parse::<i128>()
            .with_context(|| format!("{label} is not a valid i128: {s}"));
    }
    bail!("{label} must be an integer or numeric string")
}

fn load_schedule<F>(
    ctx: &RpcContext<'_>,
    schedule_id: u64,
    kind: &str,
    execute: &mut F,
) -> Result<(&'static str, JsonValue)>
where
    F: FnMut(&mut Command) -> io::Result<CommandOutput>,
{
    let id_str = schedule_id.to_string();
    match kind {
        "linear" => {
            let val = invoke_json(
                ctx,
                "vesting get_schedule",
                "get_schedule",
                &["--schedule_id", &id_str],
                execute,
            )
            .with_context(|| {
                format!(
                    "linear schedule {schedule_id} not found on contract {}",
                    ctx.contract
                )
            })?;
            Ok(("linear", val))
        }
        "tranche" => {
            let val = invoke_json(
                ctx,
                "vesting get_tranche_schedule",
                "get_tranche_schedule",
                &["--schedule_id", &id_str],
                execute,
            )
            .with_context(|| {
                format!(
                    "tranche schedule {schedule_id} not found on contract {}",
                    ctx.contract
                )
            })?;
            Ok(("tranche", val))
        }
        _ => {
            if let Ok(val) = invoke_json(
                ctx,
                "vesting get_schedule",
                "get_schedule",
                &["--schedule_id", &id_str],
                execute,
            ) {
                return Ok(("linear", val));
            }
            let val = invoke_json(
                ctx,
                "vesting get_tranche_schedule",
                "get_tranche_schedule",
                &["--schedule_id", &id_str],
                execute,
            )
            .with_context(|| {
                format!(
                    "schedule {schedule_id} not found as linear or tranche on contract {}",
                    ctx.contract
                )
            })?;
            Ok(("tranche", val))
        }
    }
}

fn show_with<F>(args: &VestingShowArgs, mut execute: F) -> Result<String>
where
    F: FnMut(&mut Command) -> io::Result<CommandOutput>,
{
    let ctx = RpcContext {
        contract: &args.contract,
        network: args.network.as_deref(),
        network_profile: args.network_profile.as_deref(),
        rpc_url: args.rpc_url.as_deref(),
        network_passphrase: args.network_passphrase.as_deref(),
        source_account: &args.source_account,
    };
    let (resolved_kind, schedule) =
        load_schedule(&ctx, args.schedule_id, &args.kind, &mut execute)?;
    let id_str = args.schedule_id.to_string();
    let claimable_val = invoke_json(
        &ctx,
        "vesting claimable",
        "claimable",
        &["--schedule_id", &id_str],
        &mut execute,
    )?;
    let claimable = parse_i128(&claimable_val, "claimable")?;
    let claimed = schedule
        .get("claimed_amount")
        .or_else(|| schedule.get("claimed"))
        .map(|v| parse_i128(v, "claimed"))
        .transpose()?
        .unwrap_or(0);
    let vested = claimed.saturating_add(claimable);

    if args.json {
        return Ok(format!(
            "{}\n",
            serde_json::to_string_pretty(&json!({
                "contract": args.contract,
                "schedule_id": args.schedule_id,
                "kind": resolved_kind,
                "vested": vested.to_string(),
                "claimed": claimed.to_string(),
                "claimable": claimable.to_string(),
                "schedule": schedule,
            }))?
        ));
    }

    let obj = schedule
        .as_object()
        .ok_or_else(|| anyhow!("schedule response must be a JSON object"))?;
    let beneficiary = obj
        .get("beneficiary")
        .and_then(JsonValue::as_str)
        .unwrap_or("<unknown>");
    let token = obj
        .get("token")
        .and_then(JsonValue::as_str)
        .unwrap_or("<unknown>");
    let status = obj
        .get("status")
        .and_then(JsonValue::as_str)
        .unwrap_or("Active");

    let mut out = String::new();
    writeln!(
        out,
        "Vesting Schedule #{} ({resolved_kind})",
        args.schedule_id
    )?;
    writeln!(out, "Contract: {}", args.contract)?;
    writeln!(out, "Beneficiary: {beneficiary}")?;
    writeln!(out, "Token: {token}")?;
    writeln!(out, "Status: {status}")?;
    writeln!(out, "Vested: {vested}")?;
    writeln!(out, "Claimed: {claimed}")?;
    writeln!(out, "Claimable: {claimable}")?;
    if let (Some(start), Some(cliff), Some(end)) = (
        obj.get("start_time"),
        obj.get("cliff_time"),
        obj.get("end_time"),
    ) {
        writeln!(out, "Timeline: start={start}, cliff={cliff}, end={end}")?;
    }
    Ok(out)
}

fn list_with<F>(args: &VestingListArgs, mut execute: F) -> Result<String>
where
    F: FnMut(&mut Command) -> io::Result<CommandOutput>,
{
    let ctx = RpcContext {
        contract: &args.contract,
        network: args.network.as_deref(),
        network_profile: args.network_profile.as_deref(),
        rpc_url: args.rpc_url.as_deref(),
        network_passphrase: args.network_passphrase.as_deref(),
        source_account: &args.source_account,
    };

    let mut matches = Vec::new();
    for id in 1..=args.max_id {
        if let Ok((kind, schedule)) = load_schedule(&ctx, id, "auto", &mut execute) {
            let owner_match = schedule
                .get("beneficiary")
                .and_then(JsonValue::as_str)
                .is_some_and(|b| b == args.owner);
            if !owner_match {
                continue;
            }
            if let Some(filter) = &args.filter {
                let status = schedule
                    .get("status")
                    .and_then(JsonValue::as_str)
                    .unwrap_or("Active");
                if !status.eq_ignore_ascii_case(filter) {
                    continue;
                }
            }
            matches.push(json!({
                "schedule_id": id,
                "kind": kind,
                "schedule": schedule,
            }));
        }
    }

    let total = matches.len();
    let page: Vec<JsonValue> = matches
        .into_iter()
        .skip(args.offset)
        .take(args.limit)
        .collect();

    if args.json {
        return Ok(format!(
            "{}\n",
            serde_json::to_string_pretty(&json!({
                "contract": args.contract,
                "owner": args.owner,
                "total": total,
                "offset": args.offset,
                "limit": args.limit,
                "schedules": page,
            }))?
        ));
    }

    let mut out = String::new();
    writeln!(
        out,
        "Vesting schedules for {} (showing {} of {total}):",
        args.owner,
        page.len()
    )?;
    for item in &page {
        let id = item["schedule_id"].as_u64().unwrap_or(0);
        let kind = item["kind"].as_str().unwrap_or("unknown");
        let status = item["schedule"]["status"].as_str().unwrap_or("Active");
        writeln!(out, "  #{id} ({kind}): {status}")?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok_output(stdout: &str) -> CommandOutput {
        CommandOutput {
            success: true,
            stdout: stdout.to_owned(),
            stderr: String::new(),
        }
    }

    fn err_output(stderr: &str) -> CommandOutput {
        CommandOutput {
            success: false,
            stdout: String::new(),
            stderr: stderr.to_owned(),
        }
    }

    #[test]
    fn show_linear_schedule_computes_vested_claimed_claimable() {
        let args = VestingShowArgs {
            contract: "CVEST".to_owned(),
            schedule_id: 1,
            kind: "linear".to_owned(),
            network: Some("testnet".to_owned()),
            network_profile: None,
            rpc_url: None,
            network_passphrase: None,
            source_account: "GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF".to_owned(),
            json: true,
        };
        let rendered = show_with(&args, |cmd| {
            let cli_args: Vec<String> = cmd
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            if cli_args.iter().any(|a| a == "get_schedule") {
                Ok(ok_output(
                    r#"{"beneficiary":"GALICE","token":"CTOKEN","claimed_amount":"400","start_time":100,"cliff_time":200,"end_time":500,"status":"Active"}"#,
                ))
            } else {
                Ok(ok_output("\"600\""))
            }
        })
        .expect("vesting show should succeed");

        let parsed: JsonValue = serde_json::from_str(&rendered).expect("valid JSON");
        assert_eq!(parsed["kind"], "linear");
        assert_eq!(parsed["claimed"], "400");
        assert_eq!(parsed["claimable"], "600");
        assert_eq!(parsed["vested"], "1000");
    }

    #[test]
    fn show_tranche_schedule_in_auto_mode() {
        let args = VestingShowArgs {
            contract: "CVEST".to_owned(),
            schedule_id: 2,
            kind: "auto".to_owned(),
            network: Some("testnet".to_owned()),
            network_profile: None,
            rpc_url: None,
            network_passphrase: None,
            source_account: "GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF".to_owned(),
            json: false,
        };
        let rendered = show_with(&args, |cmd| {
            let cli_args: Vec<String> = cmd
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            if cli_args.iter().any(|a| a == "get_schedule") {
                Ok(err_output("not a linear schedule"))
            } else if cli_args.iter().any(|a| a == "get_tranche_schedule") {
                Ok(ok_output(
                    r#"{"beneficiary":"GBOB","token":"CTOKEN","claimed_amount":"100","status":"Active"}"#,
                ))
            } else {
                Ok(ok_output("\"250\""))
            }
        })
        .expect("vesting show tranche should succeed");

        assert!(rendered.contains("Vesting Schedule #2 (tranche)"));
        assert!(rendered.contains("Vested: 350"));
        assert!(rendered.contains("Claimed: 100"));
        assert!(rendered.contains("Claimable: 250"));
    }

    #[test]
    fn show_unknown_schedule_returns_clear_error() {
        let args = VestingShowArgs {
            contract: "CVEST".to_owned(),
            schedule_id: 999,
            kind: "auto".to_owned(),
            network: Some("testnet".to_owned()),
            network_profile: None,
            rpc_url: None,
            network_passphrase: None,
            source_account: "GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF".to_owned(),
            json: false,
        };
        let err = show_with(&args, |_| Ok(err_output("Error(Contract, #2)")))
            .expect_err("unknown schedule must fail");
        let msg = format!("{err:#}");
        assert!(msg.contains("999"));
        assert!(msg.contains("CVEST"));
    }

    #[test]
    fn list_filters_by_owner_status_and_paginates() {
        let args = VestingListArgs {
            contract: "CVEST".to_owned(),
            owner: "GALICE".to_owned(),
            filter: Some("Active".to_owned()),
            offset: 1,
            limit: 1,
            max_id: 3,
            network: Some("testnet".to_owned()),
            network_profile: None,
            rpc_url: None,
            network_passphrase: None,
            source_account: "GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF".to_owned(),
            json: true,
        };
        let rendered = list_with(&args, |cmd| {
            let cli_args: Vec<String> = cmd
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            if cli_args.iter().any(|a| a == "get_schedule") {
                if cli_args.iter().any(|a| a == "1") {
                    Ok(ok_output(r#"{"beneficiary":"GALICE","status":"Active"}"#))
                } else if cli_args.iter().any(|a| a == "2") {
                    Ok(ok_output(r#"{"beneficiary":"GBOB","status":"Active"}"#))
                } else {
                    Ok(ok_output(r#"{"beneficiary":"GALICE","status":"Active"}"#))
                }
            } else {
                Ok(err_output("not found"))
            }
        })
        .expect("vesting list should succeed");

        let parsed: JsonValue = serde_json::from_str(&rendered).expect("valid JSON");
        assert_eq!(parsed["total"], 2);
        assert_eq!(parsed["schedules"].as_array().unwrap().len(), 1);
        assert_eq!(parsed["schedules"][0]["schedule_id"], 3);
    }
}
