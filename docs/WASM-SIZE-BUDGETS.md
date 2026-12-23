# WASM Size Budgets

Every deployable contract is measured in CI and must stay within the
per-contract budget committed in
[`reports/wasm-size-budgets.json`](../reports/wasm-size-budgets.json). The
budget file is versioned with the contracts, so any change to a limit shows up
in review.

## What is measured

CI builds the six contract crates for `wasm32v1-none` with the pinned Rust
toolchain (`rust-toolchain.toml`), Stellar CLI v30.1.0, and the workspace
release profile (`opt-level = "z"`, LTO, single codegen unit, symbol stripping):

```bash
stellar contract build --locked --profile release --optimize=false
```

`scripts/wasm-size-report.py` measures the byte size of each expected
`target/wasm32v1-none/release/<artifact>.wasm` file.

## Budget file

`reports/wasm-size-budgets.json` uses schema
`soroban-forge/wasm-size-budgets@1`:

```json
{
  "schema": "soroban-forge/wasm-size-budgets@1",
  "max_regression_percent": 5,
  "contracts": {
    "soroban-forge-escrow": {
      "artifact": "soroban_forge_escrow.wasm",
      "baseline_bytes": 12345,
      "budget_bytes": 13000
    }
  }
}
```

- `baseline_bytes` is the measured release artifact size at the last accepted
  budget update. The report shows each contract's delta against it.
- `budget_bytes` is the hard ceiling for the artifact.
- `max_regression_percent` is the maximum allowed growth over `baseline_bytes`
  before a change is treated as a regression. A contract fails if its size is
  above `budget_bytes` **or** more than `max_regression_percent` above
  `baseline_bytes`.

The script fails when:

- a budgeted contract's `.wasm` artifact is missing,
- a contract exceeds `budget_bytes` (`fail (over budget)`),
- a contract grows past the regression threshold (`fail (regression)`),
- a `.wasm` artifact appears that is not in the budget file, or
- the budget file does not cover exactly the six workspace contract crates.

## CI report and PR comment

The `wasm-size` job in `.github/workflows/ci.yml`:

1. builds the contract WASM artifacts with `stellar contract build`,
2. runs `scripts/wasm-size-report.py` (the step fails on any budget violation),
3. appends the Markdown table to the job summary and uploads
   `wasm-size-report-<run_id>` containing the JSON report, Markdown report, and
   budget file (always, even when the check fails),
4. on same-repository pull requests, creates or updates a single sticky PR
   comment (marker `<!-- wasm-size-report -->`) with each contract's size,
   baseline, budget, delta, and status.

Fork PRs receive a read-only `GITHUB_TOKEN`, so the comment step is skipped
for them; their size table is still available in the job summary and uploaded
artifact. Comment-posting errors are non-fatal and never hide the size result.

## Running locally

Requires the pinned toolchain with the `wasm32v1-none` target and Stellar CLI
v30.1.0 or newer:

```bash
stellar contract build --locked --profile release --optimize=false
python3 scripts/wasm-size-report.py --dry-run
```

`--dry-run` prints the report and exits `0` even if a budget is exceeded, which
is useful before opening a PR. Without `--dry-run`, the script exits non-zero
on any failure. Optional arguments:

```bash
python3 scripts/wasm-size-report.py \
  --budgets reports/wasm-size-budgets.json \
  --wasm-dir target/wasm32v1-none/release \
  --json-output wasm-size-report.json \
  --markdown-output wasm-size-report.md
```

Run the script's regression tests with:

```bash
python3 scripts/ci/test-wasm-size-report.py
```

## Raising or updating a budget

Budgets are never raised automatically. A size increase is an intentional,
reviewed change to the versioned budget file:

1. From a clean checkout of your branch, build the release artifacts with the
   pinned toolchain using the command above.
2. Run `python3 scripts/wasm-size-report.py --dry-run` and copy the measured
   size for each affected contract.
3. In `reports/wasm-size-budgets.json`, set `baseline_bytes` to the measured
   size and raise `budget_bytes` only to the reviewed headroom needed. Keep
   `budget_bytes` at or below the repository's 150,000-byte ceiling.
4. In the PR description, state the previous and new sizes, why the growth is
   necessary, and what was done to keep it minimal (for example, removing
   unused code or avoiding extra allocations).
5. A reviewer must approve the budget file diff together with the code change.

When a change makes a contract significantly smaller, update `baseline_bytes`
and `budget_bytes` downward in the same or a follow-up PR so the reclaimed
headroom is locked in.

## Adding a contract

1. Add the crate and register it in the workspace `Cargo.toml`.
2. Add its package/artifact entry to `CONTRACTS` in
   `scripts/wasm-size-report.py`.
3. Add a matching entry to `reports/wasm-size-budgets.json`.
4. Build its release WASM and run the report locally.

CI fails on unbudgeted `.wasm` artifacts and on budget files missing a contract
crate, so a new contract cannot be added without a budget entry.
