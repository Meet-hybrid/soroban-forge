use crate::cli::{
    WalletArgs, WalletBalanceArgs, WalletCommand, WalletInfoArgs, WalletListArgs, WalletTxArgs,
    WalletViewArgs,
};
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

pub fn run(args: WalletArgs) -> Result<()> {
    let runner = |command: &mut Command| command.output().map(CommandOutput::from_output);
    let rendered = match args.command {
        WalletCommand::Info(a) => info_with(&a, runner)?,
        WalletCommand::Owners(a) => owners_with(&a, runner)?,
        WalletCommand::Threshold(a) => threshold_with(&a, runner)?,
        WalletCommand::Balance(a) => balance_with(&a, runner)?,
        WalletCommand::Tx(a) => tx_with(&a, runner)?,
        WalletCommand::List(a) => list_with(&a, runner)?,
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

fn owners_with<F>(args: &WalletViewArgs, mut execute: F) -> Result<String>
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
    let owners_val = invoke_json(&ctx, "wallet owners", "get_owners", &[], &mut execute)?;
    let owners = owners_val
        .as_array()
        .ok_or_else(|| anyhow!("get_owners response must be a JSON array"))?
        .iter()
        .map(|v| {
            v.as_str()
                .map(ToOwned::to_owned)
                .ok_or_else(|| anyhow!("owner entry must be a string"))
        })
        .collect::<Result<Vec<_>>>()?;

    if args.json {
        return Ok(format!(
            "{}\n",
            serde_json::to_string_pretty(&json!({
                "contract": args.contract,
                "owners": owners,
                "count": owners.len(),
            }))?
        ));
    }

    let mut out = String::new();
    writeln!(out, "Wallet: {}", args.contract)?;
    writeln!(out, "Owners ({}):", owners.len())?;
    for owner in &owners {
        writeln!(out, "  - {owner}")?;
    }
    Ok(out)
}

fn threshold_with<F>(args: &WalletViewArgs, mut execute: F) -> Result<String>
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
    let threshold_val = invoke_json(&ctx, "wallet threshold", "get_threshold", &[], &mut execute)?;
    let threshold = threshold_val
        .as_u64()
        .ok_or_else(|| anyhow!("get_threshold response must be an unsigned integer"))?;

    if args.json {
        return Ok(format!(
            "{}\n",
            serde_json::to_string_pretty(&json!({
                "contract": args.contract,
                "threshold": threshold,
            }))?
        ));
    }
    Ok(format!(
        "Wallet: {}\nThreshold: {threshold}\n",
        args.contract
    ))
}

fn balance_with<F>(args: &WalletBalanceArgs, mut execute: F) -> Result<String>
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
    let balance_val = invoke_json(
        &ctx,
        "wallet balance",
        "balance",
        &["--token", &args.token],
        &mut execute,
    )?;
    let balance = parse_i128(&balance_val, "balance")?;

    if args.json {
        return Ok(format!(
            "{}\n",
            serde_json::to_string_pretty(&json!({
                "contract": args.contract,
                "token": args.token,
                "balance": balance.to_string(),
            }))?
        ));
    }
    Ok(format!(
        "Wallet: {}\nToken: {}\nBalance: {balance}\n",
        args.contract, args.token
    ))
}

fn info_with<F>(args: &WalletInfoArgs, mut execute: F) -> Result<String>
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
    let owners_val = invoke_json(&ctx, "wallet owners", "get_owners", &[], &mut execute)?;
    let threshold_val = invoke_json(&ctx, "wallet threshold", "get_threshold", &[], &mut execute)?;
    let balance = match &args.token {
        Some(token) => {
            let val = invoke_json(
                &ctx,
                "wallet balance",
                "balance",
                &["--token", token],
                &mut execute,
            )?;
            Some(parse_i128(&val, "balance")?.to_string())
        }
        None => None,
    };

    if args.json {
        return Ok(format!(
            "{}\n",
            serde_json::to_string_pretty(&json!({
                "contract": args.contract,
                "owners": owners_val,
                "threshold": threshold_val,
                "token": args.token,
                "balance": balance,
            }))?
        ));
    }

    let owners = owners_val
        .as_array()
        .ok_or_else(|| anyhow!("get_owners response must be a JSON array"))?;
    let mut out = String::new();
    writeln!(out, "Wallet: {}", args.contract)?;
    writeln!(out, "Threshold: {threshold_val}")?;
    writeln!(out, "Owners ({}):", owners.len())?;
    for owner in owners {
        writeln!(out, "  - {}", owner.as_str().unwrap_or("<invalid>"))?;
    }
    if let (Some(token), Some(bal)) = (&args.token, &balance) {
        writeln!(out, "Balance ({token}): {bal}")?;
    }
    Ok(out)
}

fn tx_with<F>(args: &WalletTxArgs, mut execute: F) -> Result<String>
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
    let tx_id_str = args.tx_id.to_string();
    let tx_val = invoke_json(
        &ctx,
        "wallet tx",
        "get_tx",
        &["--tx_id", &tx_id_str],
        &mut execute,
    )
    .with_context(|| {
        format!(
            "transaction {} not found on wallet {}",
            args.tx_id, args.contract
        )
    })?;

    let preview_val = if args.preview {
        Some(
            invoke_json(
                &ctx,
                "wallet tx preview",
                "get_tx_preview",
                &["--tx_id", &tx_id_str],
                &mut execute,
            )
            .with_context(|| format!("failed to load preview for transaction {}", args.tx_id))?,
        )
    } else {
        None
    };

    if args.json {
        return Ok(format!(
            "{}\n",
            serde_json::to_string_pretty(&json!({
                "contract": args.contract,
                "tx_id": args.tx_id,
                "transaction": tx_val,
                "preview": preview_val,
            }))?
        ));
    }

    let obj = tx_val
        .as_object()
        .ok_or_else(|| anyhow!("get_tx response must be a JSON object"))?;
    let status = obj
        .get("status")
        .and_then(JsonValue::as_str)
        .unwrap_or("Unknown");
    let approvals = obj
        .get("approvals")
        .and_then(JsonValue::as_array)
        .map(Vec::len)
        .or_else(|| {
            obj.get("approval_count")
                .and_then(JsonValue::as_u64)
                .map(|n| n as usize)
        })
        .unwrap_or(0);
    let expires_at = obj
        .get("expires_at")
        .or_else(|| obj.get("expiry"))
        .map(ToString::to_string)
        .unwrap_or_else(|| "none".to_owned());

    let mut out = String::new();
    writeln!(out, "Wallet: {}", args.contract)?;
    writeln!(out, "Transaction #{}", args.tx_id)?;
    writeln!(out, "Status: {status}")?;
    writeln!(out, "Approvals: {approvals}")?;
    writeln!(out, "Expiry: {expires_at}")?;
    if let Some(preview) = preview_val {
        writeln!(out, "Preview: {preview}")?;
    }
    Ok(out)
}

fn list_with<F>(args: &WalletListArgs, mut execute: F) -> Result<String>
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
    let count_val = invoke_json(&ctx, "wallet tx count", "get_tx_count", &[], &mut execute)?;
    let total = count_val
        .as_u64()
        .ok_or_else(|| anyhow!("get_tx_count response must be an unsigned integer"))?;

    let start = total.saturating_sub(args.limit).saturating_add(1);
    let mut txs = Vec::new();
    if total > 0 && args.limit > 0 {
        for tx_id in start..=total {
            let tx_id_str = tx_id.to_string();
            let tx = invoke_json(
                &ctx,
                "wallet tx",
                "get_tx",
                &["--tx_id", &tx_id_str],
                &mut execute,
            )?;
            txs.push(json!({ "tx_id": tx_id, "transaction": tx }));
        }
    }

    if args.json {
        return Ok(format!(
            "{}\n",
            serde_json::to_string_pretty(&json!({
                "contract": args.contract,
                "total": total,
                "transactions": txs,
            }))?
        ));
    }

    let mut out = String::new();
    writeln!(out, "Wallet: {} (total txs: {total})", args.contract)?;
    for entry in &txs {
        let id = entry["tx_id"].as_u64().unwrap_or(0);
        let status = entry["transaction"]["status"].as_str().unwrap_or("Unknown");
        writeln!(out, "  #{id}: {status}")?;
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
    fn info_and_json_output_include_owners_threshold_and_balance() {
        let args = WalletInfoArgs {
            contract: "CWALLET".to_owned(),
            token: Some("CTOKEN".to_owned()),
            network: Some("testnet".to_owned()),
            network_profile: None,
            rpc_url: None,
            network_passphrase: None,
            source_account: "GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF".to_owned(),
            json: true,
        };
        let rendered = info_with(&args, |cmd| {
            let cli_args: Vec<String> = cmd
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            if cli_args.iter().any(|a| a == "get_owners") {
                Ok(ok_output(r#"["GOWNER1","GOWNER2"]"#))
            } else if cli_args.iter().any(|a| a == "get_threshold") {
                Ok(ok_output("2"))
            } else {
                Ok(ok_output("\"5000000\""))
            }
        })
        .expect("wallet info should succeed");

        let parsed: JsonValue = serde_json::from_str(&rendered).expect("valid JSON");
        assert_eq!(parsed["threshold"], 2);
        assert_eq!(parsed["balance"], "5000000");
        assert_eq!(parsed["owners"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn tx_displays_status_approvals_expiry_and_preview() {
        let args = WalletTxArgs {
            contract: "CWALLET".to_owned(),
            tx_id: 7,
            preview: true,
            network: Some("testnet".to_owned()),
            network_profile: None,
            rpc_url: None,
            network_passphrase: None,
            source_account: "GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF".to_owned(),
            json: false,
        };
        let rendered = tx_with(&args, |cmd| {
            let cli_args: Vec<String> = cmd
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            if cli_args.iter().any(|a| a == "get_tx") {
                Ok(ok_output(
                    r#"{"status":"Pending","approvals":["GOWNER1"],"expires_at":12345}"#,
                ))
            } else {
                Ok(ok_output(r#"{"to":"GRECIP","amount":"1000"}"#))
            }
        })
        .expect("wallet tx should succeed");

        assert!(rendered.contains("Transaction #7"));
        assert!(rendered.contains("Status: Pending"));
        assert!(rendered.contains("Approvals: 1"));
        assert!(rendered.contains("Expiry: 12345"));
        assert!(rendered.contains("Preview:"));
    }

    #[test]
    fn unknown_tx_returns_clear_error() {
        let args = WalletTxArgs {
            contract: "CWALLET".to_owned(),
            tx_id: 999,
            preview: true,
            network: Some("testnet".to_owned()),
            network_profile: None,
            rpc_url: None,
            network_passphrase: None,
            source_account: "GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF".to_owned(),
            json: false,
        };
        let err = tx_with(&args, |_| Ok(err_output("Error(Contract, #4)")))
            .expect_err("unknown tx must fail");
        let msg = format!("{err:#}");
        assert!(msg.contains("999"));
        assert!(msg.contains("CWALLET"));
    }

    #[test]
    fn list_enumerates_recent_transactions() {
        let args = WalletListArgs {
            contract: "CWALLET".to_owned(),
            limit: 2,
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
            if cli_args.iter().any(|a| a == "get_tx_count") {
                Ok(ok_output("3"))
            } else {
                Ok(ok_output(
                    r#"{"status":"Executed","approvals":["G1","G2"]}"#,
                ))
            }
        })
        .expect("wallet list should succeed");

        let parsed: JsonValue = serde_json::from_str(&rendered).expect("valid JSON");
        assert_eq!(parsed["total"], 3);
        assert_eq!(parsed["transactions"].as_array().unwrap().len(), 2);
        assert_eq!(parsed["transactions"][0]["tx_id"], 2);
        assert_eq!(parsed["transactions"][1]["tx_id"], 3);
    }
}
