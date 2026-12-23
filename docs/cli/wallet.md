# `soroban-forge wallet`

Read-only CLI subcommands for inspecting `soroban-forge-multi-sig-wallet` contracts.

## Subcommands

- `soroban-forge wallet info --contract <ID> [--token <TOKEN_ID>] [--json]`
  Queries `get_owners`, `get_threshold`, and optionally `balance`.
- `soroban-forge wallet owners --contract <ID> [--json]`
  Queries `get_owners`.
- `soroban-forge wallet threshold --contract <ID> [--json]`
  Queries `get_threshold`.
- `soroban-forge wallet balance --contract <ID> --token <TOKEN_ID> [--json]`
  Queries `balance` for a SEP-41 token.
- `soroban-forge wallet tx --contract <ID> --tx-id <N> [--preview] [--json]`
  Queries `get_tx` and `get_tx_preview`, displaying status, approval count, and expiry.
- `soroban-forge wallet list --contract <ID> [--limit <N>] [--json]`
  Queries `get_tx_count` and fetches recent transactions.
