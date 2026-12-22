#!/usr/bin/env bash
set -euo pipefail

# TTL health-check script for Soroban Forge contracts.
# Evaluates remaining TTL ledgers from an offline JSON snapshot (--input-json)
# or live `soroban-forge ttl-audit --json`, exiting non-zero if any entry is
# below --threshold or archived (remaining <= 0).

THRESHOLD=100000
NETWORK="testnet"
CONTRACT_ID=""
KEYS_FILE=""
INPUT_JSON=""
DRY_RUN=0
SELF_TEST=0

usage() {
  cat <<'EOF'
Usage: scripts/ttl-health-check.sh [OPTIONS]

Options:
  --contract-id <ID>     Contract strkey ID (required for live RPC mode)
  --network <NET>        Network profile or RPC URL (default: testnet)
  --threshold <LEDGERS>  Minimum safe remaining ledgers (default: 100000)
  --keys <FILE>          Optional JSON key-spec file passed to ttl-audit
  --input-json <FILE>    Evaluate an offline ttl-audit JSON report
  --dry-run              Print planned actions without mutating anything
  --self-test            Run built-in offline fixture check for CI
  -h, --help             Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --contract-id) CONTRACT_ID="${2:-}"; shift 2 ;;
    --network) NETWORK="${2:-}"; shift 2 ;;
    --threshold) THRESHOLD="${2:-}"; shift 2 ;;
    --keys) KEYS_FILE="${2:-}"; shift 2 ;;
    --input-json) INPUT_JSON="${2:-}"; shift 2 ;;
    --dry-run) DRY_RUN=1; shift ;;
    --self-test) SELF_TEST=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "Unknown option: $1" >&2; usage >&2; exit 2 ;;
  esac
done

evaluate_json() {
  local json_payload="$1"
  local threshold="$2"
  JSON_PAYLOAD="$json_payload" python3 - "$threshold" <<'PY'
import json
import os
import sys

threshold = int(sys.argv[1])
data = json.loads(os.environ["JSON_PAYLOAD"])
entries = data.get("entries", [])
if not entries:
    print("FAIL: no TTL entries found in report", file=sys.stderr)
    sys.exit(1)

at_risk = []
for entry in entries:
    label = entry.get("label") or entry.get("key") or "unknown"
    rem = entry.get("remaining_ledgers")
    if rem is None or rem <= 0:
        at_risk.append((label, rem, "ARCHIVED"))
    elif rem < threshold:
        at_risk.append((label, rem, "AT_RISK"))

if at_risk:
    for label, rem, status in at_risk:
        print(f"{status}: {label} remaining_ledgers={rem} (threshold={threshold})", file=sys.stderr)
    sys.exit(1)

print(f"OK: {len(entries)} entries healthy (all >= {threshold} ledgers)")
PY
}

if [[ "$SELF_TEST" -eq 1 ]]; then
  healthy_json='{"entries":[{"label":"instance","remaining_ledgers":150000},{"label":"escrow_1","remaining_ledgers":120000}]}'
  evaluate_json "$healthy_json" "$THRESHOLD"

  risky_json='{"entries":[{"label":"instance","remaining_ledgers":5000}]}'
  if evaluate_json "$risky_json" "$THRESHOLD" 2>/dev/null; then
    echo "SELF-TEST FAILED: expected non-zero exit for below-threshold entry" >&2
    exit 1
  fi
  echo "SELF-TEST PASSED"
  exit 0
fi

if [[ -n "$INPUT_JSON" ]]; then
  if [[ "$DRY_RUN" -eq 1 ]]; then
    echo "[dry-run] evaluating $INPUT_JSON with threshold=$THRESHOLD"
  fi
  evaluate_json "$(cat "$INPUT_JSON")" "$THRESHOLD"
  exit 0
fi

if [[ -z "$CONTRACT_ID" ]]; then
  echo "Error: --contract-id or --input-json or --self-test is required" >&2
  usage >&2
  exit 2
fi

if [[ "$DRY_RUN" -eq 1 ]]; then
  echo "[dry-run] would run: soroban-forge ttl-audit --contract-id $CONTRACT_ID --network $NETWORK --threshold $THRESHOLD --json"
  exit 0
fi

cmd=(soroban-forge ttl-audit --contract-id "$CONTRACT_ID" --network "$NETWORK" --threshold "$THRESHOLD" --json)
if [[ -n "$KEYS_FILE" ]]; then
  cmd+=(--keys "$KEYS_FILE")
fi

report="$("${cmd[@]}")"
evaluate_json "$report" "$THRESHOLD"
