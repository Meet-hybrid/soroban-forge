# Testing Strategy

## Unit Tests

Each contract should have inline unit tests for core business logic.

```rust
#{cfg(test)}
mod tests {
    use super::*;
    // ... tests
}
```

## Integration Tests

Located in `tests/integration/`. Spin up a soroban environment and interact with deployed WASM.

## Cross-Contract Composition Tests

Composition scenarios live in
[`crates/composition-tests`](../../crates/composition-tests) (crate
`soroban-forge-composition-tests`). Each test deploys real contract clients
into one Soroban `Env`. The shared harness in
[`harness.rs`](../../crates/composition-tests/src/harness.rs) provides
deterministic actors, real Stellar Asset Contract tokens, and a
`ConservationLedger` that asserts exact participant balances and total token
supply after each step.

See [Cross-Contract Composition Tests](../testing/composition-tests.md) for the
flow-by-flow map and links to every test module, including failure/rollback and
conservation checks.

### Tested Composition Patterns

- **Escrow + multi-sig wallet:** threshold-approved wallet calls create and
  fund escrows, including insufficient-funds rollback and retry.
- **Subscription + vesting:** vesting claims fund prepaid subscription
  deposits, including rollback when a downstream deposit exceeds claim
  proceeds.
- **Marketplace + royalties:** escrow and subscription proceeds settle through
  royalty splits, including mid-settlement token failure rollback.
- **DAO dispatch:** passed proposals resolve disputed escrows, including rollback
  of a target's partial state change and retry after failure.

### Property Testing

Cross-contract property tests use `proptest` to generate randomized sequences of cross-contract calls and verify:

- **Conservation properties:** total value is preserved across contract boundaries.
- **Failure isolation:** a failure in one contract does not corrupt the state of others.
- **Authorization:** unauthorized cross-contract calls are rejected.

## Fuzzing

Consider using `cargo-fuzz` for parsing inputs and complex state machines.

## Chaos Testing

Persistent-storage contracts in this workspace must keep their records alive
between multi-step interactions. A silent failure mode is an entry whose TTL
expires between two legitimate calls: the next read returns `NotFound` (or
worse, a recreated default), corrupting state without surfacing an error.

Use the shared TTL chaos harness in
[`soroban-forge-test-utils::ttl`](crates/test-utils/src/ttl.rs) to exercise
contracts across arbitrary ledger gaps:

- [`advance_ledger`](crates/test-utils/src/ttl.rs) moves the test [`Env`]
  ledger sequence forward deterministically.
- [`entry_is_live`](crates/test-utils/src/ttl.rs) and
  [`entry_ttl`](crates/test-utils/src/ttl.rs) introspect a contract's
  persistent storage TTL from the test harness.
- [`chaos_drive`](crates/test-utils/src/ttl.rs) runs a seeded schedule of
  randomized operations and ledger advances against any contract that
  implements the [`ChaosTarget`](crates/test-utils/src/ttl.rs) trait. The same
  seed reproduces the same trace, so CI failures are replayable.

Demo suites for the two richest persistent-storage contracts are in:

- `crates/escrow/src/ttl_chaos.rs` — create → deposit → release/refund over
  arbitrary ledger gaps.
- `crates/multi-sig-wallet/src/ttl_chaos.rs` — submit → confirm → execute
  over arbitrary ledger gaps.

Each demo asserts the **no `NotFound` during legitimate flows** property and
prints a sample trace for inspection. When a storage refactor breaks TTL
discipline, the harness reports the seed and the exact step so the violation
can be replayed locally.

Guidelines for adding a new contract to the harness:

1. Define a small, closed enum of operations (`Create`, `Deposit`, ...).
2. Implement `ChaosTarget` with `enabled_ops` that only exposes operations
   valid in the current state.
3. In `apply_op`, classify contract errors: expected state-machine failures
   are `ExpectedFailure`; `ForgeError::NotFound` on a record that should exist
   is a `Violation`.
4. In `check_invariants`, assert every persistent record touched by the
   legitimate flow remains live via `entry_is_live`.
5. Pin the seed and assert `assert_no_violations(&trace)`.

## Coverage

Target >= 90% line coverage for stable contracts.

## CI Gates

All PRs must pass:
- `cargo test --workspace`:
- `cargo test -p soroban-forge-test-utils --all-targets --locked`
- `cargo clippy --workspace --all-targets --locked - -D warnings`
- `cargo fmt --all -- --check`
