# Cross-Contract Composition Tests

The `soroban-forge-composition-tests` crate
([`crates/composition-tests`](../../crates/composition-tests)) exercises
cross-contract flows against real contract clients in a single Soroban `Env`.
The shared harness in
[`harness.rs`](../../crates/composition-tests/src/harness.rs) supplies
deterministic actors, real Stellar Asset Contract tokens, and a
`ConservationLedger` that asserts exact per-holder balances and total token
supply after each step.

## Required Flow Coverage

| Flow | Success path | Failure / rollback path |
| :--- | :--- | :--- |
| **Escrow + multi-sig wallet** | [`threshold_approved_wallet_action_funds_and_releases_escrow`](../../crates/composition-tests/src/multi_sig_escrow.rs) | [`wallet_escrow_insufficient_funds_rolls_back_and_retry_conserves`](../../crates/composition-tests/src/multi_sig_escrow.rs), [`wallet_escrow_settlement_failure_rolls_back_and_retry_succeeds`](../../crates/composition-tests/src/wallet_escrow_settlement.rs) |
| **Subscription + vesting** | [`vesting_claim_pays_subscription_until_funds_run_out`](../../crates/composition-tests/src/vesting_subscription.rs) | [`vesting_claim_rolls_back_when_subscription_deposit_exceeds_claimed_proceeds`](../../crates/composition-tests/src/boundary_auth_rollback.rs), [`vesting_boundary_auth_failures_and_subscription_funding_rollback`](../../crates/composition-tests/src/boundary_auth_rollback.rs) |
| **Marketplace + royalties** | [`escrow_sale_proceeds_settle_to_seller_and_royalty_holder`](../../crates/composition-tests/src/royalty_settlement.rs), [`wallet_funds_prepaid_subscription_and_settles_charges_through_royalties`](../../crates/composition-tests/src/wallet_subscription_settlement.rs) | [`royalty_settlement_insufficient_funds_rolls_back_seller_transfer_and_retry_conserves`](../../crates/composition-tests/src/royalty_settlement.rs), [`escrow_boundary_auth_failures_and_settlement_rollback`](../../crates/composition-tests/src/boundary_auth_rollback.rs) |
| **DAO dispatch** | [`dao_proposal_resolves_disputed_escrow`](../../crates/composition-tests/src/dao_dispute.rs) | [`dao_dispatch_failure_rolls_back_and_retry_composes_successfully`](../../crates/composition-tests/src/dao_dispatch.rs), `dao_proposal_resolves_disputed_escrow` (failed target dispatch rollback and retry) |

Additional multi-contract conservation coverage lives in
[`full_lifecycle_conservation.rs`](../../crates/composition-tests/src/full_lifecycle_conservation.rs),
and authorization-boundary rollback tests live in
[`boundary_auth_rollback.rs`](../../crates/composition-tests/src/boundary_auth_rollback.rs).

## What the Failure Tests Prove

- **Partial downstream failure rolls back upstream work.** For example, the
  multi-sig adapter creates an escrow before its deposit fails on insufficient
  funds; the failed wallet execution leaves the transaction `Pending`, removes
  the escrow record, and restores every token balance.
- **Mid-settlement token failure is atomic.** Royalty settlement pays the
  seller leg first, then fails on the royalty leg when the payer is short; the
  seller transfer, recipient earnings, and settlement summary all roll back.
- **Failed DAO dispatch is retryable.** A DAO target resolves a disputed escrow
  and then returns an error; the escrow state and transfer roll back, the
  proposal stays `Succeeded` with its bond posted, and retrying after clearing
  the failure completes both contracts.
- **Conservation holds across success and failure.** Each scenario asserts
  exact participant balances whose sum equals the tracked token supply using
  `ConservationLedger::assert_conservation` / `assert_unchanged`.

## CI and Local Verification

The crate is a workspace member, so `cargo test --workspace --all-targets
--locked` in `.github/workflows/ci.yml` runs these tests. Focused runs:

```bash
cargo fmt --all -- --check
cargo clippy -p soroban-forge-composition-tests --all-targets --locked -- -D warnings
cargo test -p soroban-forge-composition-tests --all-targets --locked
```
