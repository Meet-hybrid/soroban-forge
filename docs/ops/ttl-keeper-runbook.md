# TTL Keeper Operations Runbook

This runbook covers ongoing Time-To-Live (TTL) maintenance, monitoring,
alerting, and archival recovery for all Soroban Forge contract crates.

## 1. Keeper Entrypoints by Contract Crate

| Contract Crate | Keeper / Inspection Entrypoints | Notes |
| --- | --- | --- |
| `soroban-forge-escrow` | `touch_ttl(escrow_id: u64)`, `ttl_info(escrow_id: u64) -> Result<u32, ForgeError>` | Extends instance + persistent escrow state; `ttl_info` returns remaining ledgers. |
| `soroban-forge-multi-sig-wallet` | `touch_ttl(token: Address)`, `touch_tx_ttl(tx_id: u64)` | Extends wallet config/token balance TTL and individual transaction TTL. |
| `soroban-forge-dao-governance` | `touch_ttl(proposal_id: u64)` | Extends instance + proposal persistent storage TTL. |
| `soroban-forge-subscription-payments` | `touch_ttl(subscription_id: u64)` | Extends instance + subscription persistent storage TTL. |
| `soroban-forge-marketplace-royalties` | `touch_ttl(collection: Address)` | Extends instance + collection royalty config TTL. |
| `soroban-forge-vesting` | `touch_ttl(schedule_id: u64)` | Extends the persistent schedule record and present per-id companion entries; permissionless, `NotFound` for unknown/archived ids. |
| `soroban-forge-cli` | `soroban-forge ttl-audit` | Off-chain RPC audit (`getLedgerEntries` + `getLatestLedger`) and extend-TTL plan generator. |

## 2. Reading Remaining TTL and Setting Thresholds

Stellar ledgers close roughly every ~5 seconds (~17,280 ledgers/day).

- **On-chain (Escrow)**: Call `ttl_info(escrow_id)` via `stellar contract invoke` to read remaining ledgers before archival.
- **Off-chain (All contracts)**: Run `soroban-forge ttl-audit`:
  ```sh
  soroban-forge ttl-audit \
    --contract-id <CONTRACT_ID> \
    --network testnet \
    --threshold 100000 \
    --keys keys.json \
    --plan extend-plan.json
  ```
- **Automated health-check script**: [`scripts/ttl-health-check.sh`](../../scripts/ttl-health-check.sh) evaluates remaining TTLs against `--threshold` (default `100000` ledgers) and exits non-zero when any entry is at risk or archived.

### Recommended Alert Thresholds

| Severity | Remaining Ledgers | Approx. Time | Action |
| --- | --- | --- | --- |
| **OK** | `>= 100,000` | `>= 5.8 days` | Normal operation. |
| **Warning** | `20,000 .. 99,999` | `1.1 .. 5.8 days` | Schedule keeper `touch_ttl` / `ttl-audit` extension. |
| **Critical** | `< 20,000` | `< 1.1 days` | Page on-call; run immediate keeper extension. |
| **Archived** | `0` / missing | Expired | Execute archival recovery procedure (§5). |

## 3. Keeper Deployment & Scheduling

### Systemd Service & Timer (Recommended)

```ini
# /etc/systemd/system/soroban-forge-ttl-keeper.service
[Unit]
Description=Soroban Forge TTL Keeper Health Check
After=network-online.target

[Service]
Type=oneshot
User=soroban-keeper
Environment=NETWORK=mainnet
Environment=THRESHOLD=100000
ExecStart=/usr/local/bin/ttl-health-check.sh --contract-id <CONTRACT_ID> --network ${NETWORK} --threshold ${THRESHOLD}
MemoryMax=256M
CPUQuota=25%
```

```ini
# /etc/systemd/system/soroban-forge-ttl-keeper.timer
[Unit]
Description=Run Soroban Forge TTL Keeper every 6 hours

[Timer]
OnCalendar=*-*-* 00/6:00:00
RandomizedDelaySec=300
Persistent=true

[Install]
WantedBy=timers.target
```

### Cron / Container Alternative

- **Interval**: Every 6 hours (`0 */6 * * *`) for active contracts; every 24 hours for low-churn contracts.
- **Resource limits**: 256 MiB RAM, 0.25 CPU, 30s RPC timeout per call.

## 4. Monitoring, Metrics & Dashboard Spec

Track and alert on:
- `soroban_forge_ttl_min_remaining_ledgers{contract,key_type}` (gauge)
- `soroban_forge_ttl_at_risk_entries{contract}` (gauge; alert if `> 0` for 2 consecutive runs)
- `soroban_forge_ttl_keeper_last_success_timestamp` (gauge; alert if age `> 12h`)
- `soroban_forge_ttl_keeper_errors_total` (counter; alert on any increase)

**On-call triage**:
1. Check `soroban-forge ttl-audit --contract-id <ID> --network <NET> --json`.
2. Verify RPC endpoint health (`getLatestLedger`).
3. Run `scripts/ttl-health-check.sh --dry-run` to preview affected keys before mutating state.

## 5. Archival Recovery & Dry-Run Procedure

If a persistent or instance entry expires and is archived:

1. **Dry-run inspection** (no ledger writes):
   ```sh
   scripts/ttl-health-check.sh --dry-run --contract-id <CONTRACT_ID> --network <NETWORK>
   soroban-forge ttl-audit --contract-id <CONTRACT_ID> --network <NETWORK> --keys keys.json --plan extend-plan.json
   ```
2. **Restore archived entry**:
   ```sh
   stellar contract restore --id <CONTRACT_ID> --network <NETWORK> --source-account <KEEPER>
   ```
3. **Extend TTL via keeper entrypoint or plan**:
   ```sh
   stellar contract invoke --id <CONTRACT_ID> --network <NETWORK> --source-account <KEEPER> -- touch_ttl --<id_arg> <ID>
   ```
4. **Rollback / Abort**: If a dry-run reveals unexpected fee estimates or wrong contract ID, abort before submitting any `restore` or `touch_ttl` transaction; dry-run commands perform zero on-chain mutations.

## 6. Verification & Proof References

- **CLI `ttl-audit` unit tests**: `cargo test -p soroban-forge-cli ttl_audit` (`crates/cli/src/commands/ttl_audit.rs`)
- **Escrow TTL tests**: `cargo test -p soroban-forge-escrow touch_ttl` (`crates/escrow/src/lib.rs`)
- **Automated health-check self-test**: `bash scripts/ttl-health-check.sh --self-test`
