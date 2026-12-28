# `soroban-forge vesting`

Read-only CLI subcommands for inspecting `soroban-forge-vesting` linear and tranche schedules (the CLI queries the linear and discrete-tranche record views; cliffed-tranche schedules are read through `get_tranche_vesting_schedule`).

## Subcommands

- `soroban-forge vesting show --contract <ID> --schedule-id <N> [--kind auto|linear|tranche] [--json]`
  Queries `get_schedule` / `get_tranche_schedule` and `claimable`, reporting `vested`, `claimed`, `claimable`, metadata, and timeline.
- `soroban-forge vesting list --contract <ID> --owner <ADDR> [--filter <STATUS>] [--offset <N>] [--limit <N>] [--max-id <N>] [--json]`
  Enumerates schedules for an owner with status filtering and pagination.
