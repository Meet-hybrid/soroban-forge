# Guardian recovery walkthrough

How to replace one lost owner key of a multi-sig wallet, call by call. For the
contract interface see [multi-sig-wallet.md](multi-sig-wallet.md).

## Roles

| Role | Can do |
|---|---|
| Owners (at the wallet threshold) | Install or replace the guardian set |
| Any one current owner | Cancel a pending recovery |
| Any one guardian | Propose a recovery, approve a proposal |
| Anyone | Execute a recovery once it is ready, read state |

The **recovery delay** is the minimum time between the guardian threshold being
met and execution. It must be at least `MIN_RECOVERY_DELAY_SECONDS` (172800,
48 hours). It gives owners time to cancel a proposal they did not want.

`cancel_recovery` accepts any current owner, including the one being replaced.
Recovery therefore works for a key that is **lost**. Someone who holds a
**stolen** owner key can cancel it.

## Example setup

Owners A, B and C with a wallet threshold of 2. Guardians G1, G2 and G3 with a
guardian threshold of 2. C loses their key; D is the replacement.

```bash
# WALLET is the contract id; A, B, C, D, G1, G2, G3 are account addresses.
invoke() {
  source=$1; shift
  stellar contract invoke --id "$WALLET" --source-account "$source" \
    --network testnet -- "$@"
}
```

`--source-account` takes the name of a key in your Stellar CLI keystore. The
calls below assume identities named `a`, `b`, `g1` and `g2`.

## Walkthrough

### 1. Install guardians

```bash
invoke a set_guardians --approvers "[\"$A\",\"$B\"]" \
  --guardians "[\"$G1\",\"$G2\",\"$G3\"]" \
  --guardian_threshold 2 --delay_seconds 172800
```

Every listed approver must sign. With more than one approver, use your wallet's
multi-party signing flow: a single `--source-account` only signs for itself.

**After:** `get_guardians` returns G1, G2, G3; `get_guardian_threshold` returns
2; `get_recovery_delay` returns 172800.

### 2. Propose

```bash
invoke g1 propose_recovery --guardian "$G1" --lost_owner "$C" --new_owner "$D"
```

**After:** `get_recovery --lost_owner "$C"` shows `new_owner` D, `approvals`
[G1] and no `executable_after`. Owners are unchanged.

### 3. Approve

```bash
invoke g2 approve_recovery --guardian "$G2" --lost_owner "$C"
```

**After:** `approvals` is [G1, G2] and `executable_after` is the ledger time of
this call plus 172800. It is never moved by later approvals. With a guardian
threshold of 1, the proposal itself starts the delay.

### 4. Wait

Owners can still cancel (see below). Nothing else changes.

### 5. Execute

```bash
invoke a execute_recovery --lost_owner "$C"
```

No authorization is required; `a` only pays the fee.

**After:** the owners are A, B and D, with D in C's position. The wallet
threshold is still 2. C's confirmations on pending transactions are cleared,
and `get_recovery` for C returns nothing.

### Cancel

```bash
invoke a cancel_recovery --canceller "$A" --lost_owner "$C"
```

**After:** the proposal is gone and the owners are unchanged. A guardian can
propose again, and approvals and the delay start from zero. Cancel works while
the wallet is paused.

## State transitions

| From | Call | To |
|---|---|---|
| No proposal | `propose_recovery` | Collecting approvals |
| Collecting approvals | `approve_recovery` reaching the threshold | Delay running |
| Delay running | time passes `executable_after` | Ready |
| Ready | `execute_recovery` succeeds | No proposal, owner replaced |
| Any pending state | `cancel_recovery` | No proposal |

A pending proposal has no expiry.

## Errors

A failed call changes nothing: the whole invocation is rolled back.

| Situation | Call | Error |
|---|---|---|
| Wallet not initialized | `set_guardians`, `propose_recovery` | `NotInitialized` |
| Fewer than threshold distinct owner approvers | `set_guardians` | `Unauthorized` |
| Empty or duplicate guardians, bad threshold, delay under 48 hours | `set_guardians` | `InvalidInput` |
| Caller is not a guardian | `propose_recovery`, `approve_recovery` | `Unauthorized` |
| Guardian approves twice | `approve_recovery` | `Unauthorized` |
| `lost_owner` is not an owner, or `new_owner` already is | `propose_recovery` | `InvalidInput` |
| A proposal for `lost_owner` already exists | `propose_recovery` | `InvalidInput` |
| No proposal for `lost_owner` | `approve_recovery`, `cancel_recovery`, `execute_recovery` | `NotFound` |
| Caller is not a current owner | `cancel_recovery` | `Unauthorized` |
| Too few approvals | `execute_recovery` | `InvalidInput` |
| Delay not elapsed | `execute_recovery` | `InvalidInput` |
| Wallet paused | `propose_recovery`, `approve_recovery`, `execute_recovery` | `Unauthorized` |

A missing signature fails host authorization before any of these changes are
kept.

## Recovering from a stuck recovery

| Symptom | Cause | What to do |
|---|---|---|
| `InvalidInput` and no `executable_after` | Threshold not reached | Have another guardian approve |
| `InvalidInput` and no `executable_after`, although approvals now meet the threshold | Owners lowered the threshold after the approvals | Have a guardian who has not approved do so, or cancel and propose again |
| `InvalidInput` after `executable_after` | A guardian who approved was removed, or the threshold was raised | Have another current guardian approve. If none is left, cancel and propose again |
| `InvalidInput` after `executable_after`, approvals valid | `lost_owner` was already removed, or `new_owner` became an owner | Cancel, then propose again if still needed. The stale proposal stays until cancelled |
| `Unauthorized` on execute | Wallet paused | Resume with `resume_wallet`, then execute. The delay keeps running while paused |
| Wrong `new_owner` proposed | Mistake in step 2 | Cancel, then propose again |

**Rollback after execution:** there is no undo. Run a new recovery, or use the
owners' `add_owner` and `remove_owner` transactions.

## Runnable test scenario

The full flow (install, propose, approve, wait, execute) is
`happy_path_swaps_owner_after_delay` in
[recovery_tests.rs](../../crates/multi-sig-wallet/src/recovery_tests.rs):

```bash
cargo test -p soroban-forge-multi-sig-wallet happy_path_swaps_owner_after_delay
```

To run every recovery case:

```bash
cargo test -p soroban-forge-multi-sig-wallet recovery_tests
```

| Test | Covers |
|---|---|
| `execute_one_second_before_delay_fails` | Early execution |
| `owner_can_cancel_recovery` | Cancel |
| `non_guardian_cannot_propose` | Wrong signer |
| `duplicate_approval_rejected` | Duplicate approval |
| `cannot_run_while_paused` | Pause |
| `recovery_scrubs_the_replaced_owners_confirmations` | Confirmation clean-up |
| `a_guardian_cannot_reset_an_active_proposal` | Competing proposal |
| `removed_guardians_approvals_stop_counting` | Guardian removed |
| `raised_guardian_threshold_applies_to_pending_recoveries` | Threshold raised |
