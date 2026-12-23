# Soroban Forge Shared Error Reference

The [`ForgeError`](../../crates/shared-utils/src/errors.rs) enum provides a unified, cross-contract error domain for Soroban Forge. It ensures consistent error semantics across CLI tools, indexers, and client SDKs.

Error codes start at `1` (`0` is reserved by the Soroban host runtime).

---

## Error Catalog

| Code | Variant | Description | Contract Contexts |
| :---: | :--- | :--- | :--- |
| `1` | `Unauthorized` | Caller lacks authorization for the action. | Escrow, Vesting, Multi-Sig, DAO, Subscription, Royalties |
| `2` | `NotFound` | The requested entity or configuration does not exist. | Escrow, Vesting, Multi-Sig, DAO, Subscription, Royalties |
| `3` | `InvalidInput` | One or more input arguments failed validation. | Escrow, Vesting, Multi-Sig, DAO, Subscription, Royalties |
| `4` | `InsufficientFunds` | Insufficient contract balance to satisfy operation. | Multi-Sig Wallet, Subscription Payments |
| `5` | `AlreadyInitialized` | Entity or configuration was already initialized. | Multi-Sig Wallet, DAO Governance |
| `6` | `NotInitialized` | Contract requires configuration before executing this call. | Multi-Sig Wallet, DAO Governance |
| `7` | `DeadlineReached` | Operation attempted after its deadline or before due time. | Escrow, Vesting, Multi-Sig, DAO |
| `8` | `InsufficientAllowance` | Required token allowance is lower than amount spent. | Shared token utilities |
| `9` | `ArithmeticOverflow` | Mathematical computation overflowed integer bounds. | Escrow, Vesting, Multi-Sig, DAO, Subscription, Royalties |
| `10` | `Custom` | Contract-specific error not mapped to standard variants. | Generic extension |
| `11` | `TokenTransferFailed` | SEP-41 token invocation failed (transfer rejected or aborted). | Escrow, Vesting, Multi-Sig, DAO, Subscription, Royalties |
| `12` | `ContractInvocationFailed` | Cross-contract execution reverted or host aborted. | Multi-Sig Wallet, DAO Governance |
| `13` | `WithdrawalLimitExceeded` | Withdrawal exceeds configured rolling velocity limit. | Multi-Sig Wallet |
| `14` | `SubscriptionPastDue` | Subscription is past due and must be caught up. | Subscription Payments |
| `15` | `ProposerCooldown` | Proposer reached maximum allowed concurrent active proposals. | DAO Governance |
| `16` | `ReleasePending` | A seller's release request is waiting out its review window, so the buyer's refund is blocked. | Escrow |
| `17` | `InvalidState` | The current lifecycle state does not allow the operation. | Escrow, DAO Governance |
| `18` | `TrancheIndexOutOfRange` | A per-tranche operation addressed an index outside the schedule's tranche table. | Vesting |
| `19` | `ArbiterNotRegistered` | The selected arbiter is not in the external arbiter registry. | Escrow |
| `20` | `ArbiterAlreadyRegistered` | The arbiter is already present in the external arbiter registry. | Escrow |
| `21` | `InsufficientProposerPower` | Proposer lacks the configured minimum effective voting power. | DAO Governance |
| `22` | `ProposalExpired` | A succeeded proposal was not executed within its grace period. | DAO Governance |

---

## Mapping errors in clients

`soroban-forge-shared-utils` exports the mapping that Rust callers (tests,
off-chain tools, other contracts) use to turn any failure into one typed value.
The TypeScript SDK's `FORGE_ERRORS` registry is generated from the same enum,
and a test checks that the names and codes on both sides agree.

| Item | Use |
| :--- | :--- |
| `ForgeError::ALL`, `code()`, `from_code(u32)`, `TryFrom<u32>` | Convert between a variant and its on-chain code. Unknown codes return `None` / `Err(code)`. |
| `ForgeError::name()` | Variant name, as in `errors.json` and `FORGE_ERRORS`. |
| `ForgeError::category()` | Broad class (`ErrorCategory`): `Authorization`, `NotFound`, `Validation`, `Funds`, `State`, `Timing`, `Arithmetic`, `External`, `ContractSpecific`. |
| `ForgeError::is_retryable()` | `true` for `DeadlineReached`, `WithdrawalLimitExceeded`, `SubscriptionPastDue` and `ProposerCooldown`: the same call can succeed later. |
| `SdkError` | Typed client error: `Contract(ForgeError)`, `UnknownContract(u32)`, `Aborted`, `Decode`, `Rpc(RpcErrorKind)`, `Timeout { waited_ledgers }`. |
| `SdkError::from_try_call` | Maps a generated client's `try_*` result to `Result<T, SdkError>`. |
| `SdkError::from_host_error`, `from_invoke_error`, `From` impls | Map a host `Error` or `InvokeError`; non-contract host errors become `Aborted`. |
| `SdkError::rpc(code)`, `RpcErrorKind::from_code` | Classify a JSON-RPC error code (`-32700`, `-32600..=-32603`, server range `-32099..=-32000`). |
| `SdkError::timeout(ledgers)` | A transaction that was not confirmed in time. |
| `SdkError::is_retryable()` | Retryable contract errors, `Internal`/server RPC errors and timeouts. |

```rust
use soroban_forge_shared_utils::{ForgeError, SdkError};

match SdkError::from_try_call(client.try_release(&escrow_id)) {
    Ok(()) => {}
    Err(SdkError::Contract(ForgeError::Unauthorized)) => { /* ask the right party to sign */ }
    Err(error) if error.is_retryable() => { /* back off and retry */ }
    Err(error) => return Err(error),
}
```

---

## Detailed Error Semantics

### `ForgeError::Unauthorized` (1)
Emitted when an identity check fails before or during contract logic execution.
- **Escrow**: Caller attempting to cancel, release, or refund without being the designated party.
- **Vesting**: Non-funder calling `revoke` or `reassign_beneficiary`.
- **Multi-Sig**: Non-owner calling `submit`, `confirm`, `reject`, or governance functions.
- **DAO**: Non-proposer calling `cancel_proposal`.
- **Subscription**: Non-subscriber calling `pause`, `resume`, `cancel`, or `set_quotas`.

### `ForgeError::NotFound` (2)
Emitted when an identifier does not resolve to an existing record.
- Non-existent `escrow_id`, `schedule_id`, `tx_id`, `proposal_id`, or `subscription_id`.
- Querying unconfigured royalty records or missing custody balances.

### `ForgeError::InvalidInput` (3)
Emitted when an argument violates validation constraints or state preconditions.
- Non-positive amounts (`amount <= 0`).
- Non-positive time durations (`period == 0`, `timeout == 0`, `window_seconds == 0`).
- State mismatch: calling `release` on an unfunded escrow, or `confirm` on an executed transaction.
- Duplicate entries: duplicate owners in multi-sig initialization, duplicate tokens in an escrow basket, duplicate metrics in subscription quotas.
- Exceeding bounds: `seller_bps > 10_000`, `max_periods > 32`, `sales.len() > 20`, `tranches.len() > 32`.

### `ForgeError::InsufficientFunds` (4)
Emitted when a multi-sig withdrawal exceeds custodied token balance, or when a prepaid subscription withdrawal exceeds deposited balance.

### `ForgeError::AlreadyInitialized` (5)
Emitted when invoking one-time initialization functions more than once:
- `MultiSigWallet::initialize`
- `DaoGovernance::initialize`
- `DaoGovernance::configure_bond`

### `ForgeError::NotInitialized` (6)
Emitted when an operation requires prior configuration:
- Calling `MultiSigWallet::submit` on an uninitialized wallet.
- Calling `DaoGovernance::vote` before setting the governance token.
- Calling `DaoGovernance::propose` before configuring the proposal bond.

### `ForgeError::DeadlineReached` (7)
Emitted when a time condition is violated:
- Voting after `voting_ends`.
- Calling `refund_expired` before timeout has elapsed.
- Submitting or confirming an expired multi-sig transaction.
- Dependent proposal required an unexecuted prerequisite.

### `ForgeError::ArithmeticOverflow` (9)
Emitted when an arithmetic calculation would exceed maximum integer bounds (`i128::MAX` or `u64::MAX`).

### `ForgeError::TokenTransferFailed` (11)
Emitted when a SEP-41 token contract invocation fails. All token failures (insufficient balance, missing trustline, undeployed token contract) are bucketed here to avoid ambiguous error forwarding.

### `ForgeError::ContractInvocationFailed` (12)
Emitted when a target cross-contract call reverts:
- Multi-sig wallet executing an opaque or typed cross-contract call.
- DAO governance executing an approved proposal action against a target contract.

### `ForgeError::WithdrawalLimitExceeded` (13)
Emitted when a multi-sig withdrawal exceeds the rolling window token velocity limit.

### `ForgeError::SubscriptionPastDue` (14)
Emitted when an operation cannot proceed because a subscription is in arrears (`PastDue`).

### `ForgeError::ProposerCooldown` (15)
Emitted when a proposer attempts to create a proposal while already having 5 concurrent active proposals (`DEFAULT_MAX_ACTIVE_PROPOSALS`).

### `ForgeError::ReleasePending` (16)
Emitted when a seller's release request is waiting out its review window and the buyer tries to take the funds back by refunding. The buyer cannot wait out the deadline to reclaim funds the seller has already asked to be paid; the buyer can use `approve_release` or raise a `dispute` instead. This applies to the buyer-authorized `refund` and `refund_basket` paths and to the permissionless `refund_expired` path while a release request is pending; a second `request_release` or `request_release_basket` while one is already waiting also returns it. It is kept distinct from `InvalidInput` so a wallet can explain why the refund was refused and offer the dispute path.

### `ForgeError::InvalidState` (17)
Emitted when an operation is rejected because the current lifecycle state does not allow it. Checked call sites include:
- **DAO Governance**: `revise_vote` on a proposal that is not `Active` (expired, cancelled, executed, or defeated).
- **Escrow**: arbiter replacement (`update_arbiter_index`) when the escrow status is neither `Pending` nor `Funded`.

Callers should inspect the entity's current state and retry only when it enters a state that allows the operation.

### `ForgeError::TrancheIndexOutOfRange` (18)
Emitted by `claim_tranche` and `claimable_tranche` when `tranche_index` is greater than or equal to the number of tranches in the cliffed tranche schedule. Inspect `get_tranche_vesting_schedule(schedule_id).tranches.len()` and retry with a zero-based index in range.

### `ForgeError::ArbiterNotRegistered` (19)
Emitted by Escrow `create_escrow_with_registry` when the chosen arbiter is not in the registry (never registered or since removed), and by `remove_arbiter` for an unregistered address. Choose a registered arbiter or ask the arbiter to call `register_arbiter`. Escrows that already selected an arbiter are unaffected by later removal.

### `ForgeError::ArbiterAlreadyRegistered` (20)
Emitted by Escrow `register_arbiter` when the arbiter is already registered. No action is needed.

### `ForgeError::InsufficientProposerPower` (21)
Emitted by `propose` and `propose_with_delay` when the proposer's effective voting power, including delegated weight, is below `get_min_proposer_voting_power()`. The threshold defaults to zero, which disables the check.

### `ForgeError::ProposalExpired` (22)
Emitted by `execute` when a succeeded proposal's execution grace period has passed. The rejected call changes nothing; anyone can then call `expire_proposal` to mark the proposal `Expired` and forfeit its bond to the treasury.
