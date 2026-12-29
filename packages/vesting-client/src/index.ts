import { Buffer } from "buffer";
import { Address } from "@stellar/stellar-sdk";
import {
  AssembledTransaction,
  Client as ContractClient,
  ClientOptions as ContractClientOptions,
  MethodOptions,
  Result,
  Spec as ContractSpec,
} from "@stellar/stellar-sdk/contract";
import type {
  u32,
  i32,
  u64,
  i64,
  u128,
  i128,
  u256,
  i256,
  Option,
  Timepoint,
  Duration,
} from "@stellar/stellar-sdk/contract";
export * from "@stellar/stellar-sdk";
export * as contract from "@stellar/stellar-sdk/contract";
export * as rpc from "@stellar/stellar-sdk/rpc";

if (typeof window !== "undefined") {
  //@ts-ignore Buffer exists
  window.Buffer = window.Buffer || Buffer;
}





/**
 * One entry of a tranche schedule's unlock table: an amount that becomes
 * claimable at a fixed offset from the schedule start.
 *
 * A grant agreement's "25% at TGE, 25% at +6 months, 50% at +12 months"
 * is three of these, not a ramp.
 */
export interface Tranche {
  /**
 * Amount that unlocks at `unlock_at`; must be positive.
 */
amount: i128;
  /**
 * Seconds after `start` at which this tranche unlocks. Compared as an
 * offset, so `u64::MAX` is a valid (never-reached) boundary rather than
 * an overflow.
 */
unlock_at: u64;
}

/**
 * Lifecycle state of a vesting schedule.
 */
export type VestingStatus = {tag: "Locked", values: void} | {tag: "Vesting", values: void} | {tag: "Completed", values: void} | {tag: "Revoked", values: void};


/**
 * Read-only status summary for a linear vesting schedule, exposing its
 * configured cliff alongside live accrual and lifecycle state.
 */
export interface ScheduleStatus {
  /**
 * Amount currently claimable by the active beneficiary.
 */
claimable: i128;
  /**
 * Total amount claimed so far across all beneficiaries.
 */
claimed: i128;
  /**
 * Configured cliff offset in seconds from `start` (`0` when no cliff is configured).
 */
cliff: u64;
  /**
 * Absolute ledger timestamp at which the cliff ends (`start + cliff`).
 */
cliff_timestamp: u64;
  /**
 * Total schedule duration in seconds from `start`.
 */
duration: u64;
  /**
 * Ledger timestamp at which vesting began (creation time).
 */
start: u64;
  /**
 * Current derived lifecycle state (`Locked`, `Vesting`, `Completed`, `Revoked`).
 */
status: VestingStatus;
  /**
 * Total token allocation of the schedule.
 */
total_amount: i128;
}


/**
 * Preview of claimable tokens and tranche/unlock timing.
 */
export interface TranchePreview {
  /**
 * Amount claimable at the evaluation timestamp.
 */
claimable: i128;
  /**
 * Ledger timestamp at which the preview was evaluated.
 */
evaluated_timestamp: u64;
  /**
 * Ledger timestamp of the next unlock boundary, or `None` if fully unlocked or terminal.
 */
next_unlock_timestamp: Option<u64>;
}


/**
 * A vesting schedule whose unlock table is an explicit list of tranches
 * instead of a cliff-plus-ramp.
 *
 * A separate record from [`VestingSchedule`] on purpose: the linear record's
 * wire shape stays untouched, and the two kinds sit under distinct
 * `DataKey` variants while sharing one monotonic id counter.
 *
 * ## Revocation
 *
 * `revoke_tranche_schedule` freezes the cumulative unlocked amount at the
 * revocation ledger timestamp in `revoked_unlocked`, refunds the locked
 * remainder to `funder` in the same call, and records that refunded total in
 * `refunded_amount`. Tranches already unlocked remain claimable by
 * `beneficiary`; no further tranches unlock, and claiming once the unlocked
 * balance is drained is rejected with [`ForgeError::InvalidInput`].
 */
export interface TrancheSchedule {
  /**
 * Recipient of the unlocked tokens.
 */
beneficiary: string;
  /**
 * Amount already claimed by the beneficiary.
 */
claimed: i128;
  /**
 * Party that funded the grant; the only address that may call
 * `revoke_tranche_schedule`. Authorizes creation and pays the total in,
 * mirroring the linear `funder` convention.
 */
funder: string;
  /**
 * Locked remainder refunded to the funder upon revocation (`0` until
 * revoked).
 */
refunded_amount: i128;
  /**
 * Unlocked amount frozen at the revocation ledger timestamp (`Some`
 * exactly when `status` is `Revoked`). `claimable` after revocation
 * returns `revoked_unlocked - claimed`; nothing further unlocks.
 */
revoked_unlocked: Option<i128>;
  /**
 * Ledger timestamp the tranche offsets are measured from (creation
 * time).
 */
start: u64;
  /**
 * Current lifecycle state.
 */
status: VestingStatus;
  /**
 * Token contract whose balance is drawn down.
 */
token: string;
  /**
 * Sum of every tranche amount; the amount unlocked at the last unlock.
 */
total_amount: i128;
  /**
 * The immutable unlock table, ordered by strictly increasing
 * `unlock_at`. Non-empty and at most [`MAX_TRANCHES`] long.
 */
tranches: Array<Tranche>;
}


/**
 * A single token-vesting schedule.
 */
export interface VestingSchedule {
  /**
 * Recipient of the vested tokens.
 */
beneficiary: string;
  /**
 * Amount claimed by the current beneficiary during this assignment.
 */
beneficiary_claimed: i128;
  /**
 * Total amount already paid across all beneficiaries.
 */
claimed: i128;
  /**
 * Seconds after `start` at which claims become possible.
 */
cliff: u64;
  /**
 * Seconds after `start` at which the schedule is fully vested.
 */
duration: u64;
  /**
 * Party that funded the grant; the only address that may `revoke`.
 */
funder: string;
  /**
 * Number of successful beneficiary reassignments.
 */
reassignment_count: u32;
  /**
 * Amount vested when the current beneficiary assignment began.
 */
reassignment_vested: i128;
  /**
 * Vested amount frozen at revocation (`Some` exactly when `status` is
 * `Revoked`); `claim` pays only up to it.
 */
revoked_vested: Option<i128>;
  /**
 * Ledger timestamp at which vesting begins (creation time).
 */
start: u64;
  /**
 * Current lifecycle state.
 */
status: VestingStatus;
  /**
 * Token contract whose balance is drawn down.
 */
token: string;
  /**
 * Total amount to vest linearly between `cliff` and `duration`.
 */
total_amount: i128;
}


/**
 * Arguments for creating a single linear vesting schedule via
 * [`create_schedules_batch`](Self::create_schedules_batch).
 *
 * Mirrors the scalar arguments of [`create_schedule`](Self::create_schedule)
 * so a batch of identical-shaped grants can be validated and funded in one
 * atomic call.
 */
export interface CreateScheduleArgs {
  /**
 * Recipient of the vested tokens.
 */
beneficiary: string;
  /**
 * Seconds after `start` at which claims become possible.
 */
cliff: u64;
  /**
 * Seconds after `start` at which the schedule is fully vested.
 */
duration: u64;
  /**
 * Token contract whose balance is drawn down.
 */
token: string;
  /**
 * Total amount to vest linearly between `cliff` and `duration`.
 */
total_amount: i128;
}


/**
 * One independently vested tranche: `amount` ramps linearly from `cliff`
 * to `duration`, both offsets in seconds from the schedule start.
 *
 * `duration > 0` and `cliff <= duration`; `cliff == duration` vests the whole
 * amount at once at the cliff. Different tranches may overlap or have
 * unrelated cliffs and durations.
 */
export interface VestingTranche {
  /**
 * Total amount belonging to this tranche; must be positive.
 */
amount: i128;
  /**
 * Seconds after the schedule start at which this tranche begins vesting.
 */
cliff: u64;
  /**
 * Seconds after the schedule start at which this tranche is fully vested.
 */
duration: u64;
}


/**
 * A vesting schedule made of independent cliff-plus-ramp tranches.
 *
 * Shares the monotonic id space with the linear and discrete-tranche
 * schedules under its own persistent key. `tranche_claimed[i]` tracks what
 * has been paid out of `tranches[i]`, so per-tranche and aggregate claims
 * reconcile exactly.
 */
export interface TrancheVestingSchedule {
  /**
 * Current recipient of vested tokens.
 */
beneficiary: string;
  /**
 * Total amount already paid across all tranches.
 */
claimed: i128;
  /**
 * Party that funded the grant.
 */
funder: string;
  /**
 * Vested amount frozen at revocation (`None`; revocation remains linear
 * and discrete-tranche only).
 */
revoked_vested: Option<i128>;
  /**
 * Ledger timestamp the tranche cliffs and durations are measured from.
 */
start: u64;
  /**
 * Current lifecycle state.
 */
status: VestingStatus;
  /**
 * Token contract whose balance is drawn down.
 */
token: string;
  /**
 * Sum of every tranche amount.
 */
total_amount: i128;
  /**
 * Cumulative amount already claimed from each tranche, indexed alike.
 */
tranche_claimed: Array<i128>;
  /**
 * Immutable per-tranche schedules, in creation order.
 */
tranches: Array<VestingTranche>;
}










/**
 * Shared error type used across all Soroban Forge contracts.
 *
 * Defining a single error enum in `shared-utils` keeps the on-chain error
 * space consistent and intelligible to SDK consumers, and avoids every
 * contract re-declaring the same failure modes. Contract crates may expose
 * their own domain-specific errors, but should prefer these where they fit.
 *
 * Error codes start at 1; code 0 is reserved by the Soroban host.
 */
export const ForgeError = {
  /**
   * The caller is not permitted to perform this action.
   */
  1: {message:"Unauthorized"},
  /**
   * The requested entity (escrow, proposal, subscription, ...) does not exist.
   */
  2: {message:"NotFound"},
  /**
   * One or more arguments failed validation (e.g. zero amount, bad address).
   */
  3: {message:"InvalidInput"},
  /**
   * The contract does not hold enough balance to satisfy the operation.
   */
  4: {message:"InsufficientFunds"},
  /**
   * The entity was already initialised; re-initialisation is rejected.
   */
  5: {message:"AlreadyInitialized"},
  /**
   * The entity was expected to be initialised but was not.
   */
  6: {message:"NotInitialized"},
  /**
   * An operation was attempted after its deadline elapsed.
   */
  7: {message:"DeadlineReached"},
  /**
   * A required token allowance was lower than the amount being spent.
   */
  8: {message:"InsufficientAllowance"},
  /**
   * An arithmetic operation overflowed.
   */
  9: {message:"ArithmeticOverflow"},
  /**
   * Contract-specific error that does not map to the categories above.
   */
  10: {message:"Custom"},
  /**
   * A SEP-41 token invocation failed (insufficient balance, missing or
   * deauthorized trustline, undeployed token contract, or token-logic
   * rejection). The raw token error discriminant is intentionally not
   * forwarded — callers cannot tell which contract produced a forwarded
   * code, so it is bucketed; the root cause remains visible in the
   * transaction's diagnostic events.
   */
  11: {message:"TokenTransferFailed"},
  /**
   * A cross-contract invocation failed (target reverted or host
   * abort). The target reverts are surfaced here so the caller can
   * distinguish them from token-transfer failures, and the invoking
   * transaction is left un-executed.
   */
  12: {message:"ContractInvocationFailed"},
  /**
   * The requested withdrawal would push a token's rolling-window total
   * past its configured withdrawal limit. Kept distinct from
   * [`ForgeError::InvalidInput`] so a caller can tell a policy rejection
   * (a valid withdrawal that is too large right now) from a malformed
   * argument.
   */
  13: {message:"WithdrawalLimitExceeded"},
  /**
   * A subscription is in the `PastDue` lapsed state and the requested
   * operation cannot be performed until a catch-up charge restores it to
   * `Active`. Kept distinct from [`ForgeError::DeadlineReached`] so a caller
   * can tell a lapsed billing state from an argument that was merely
   * too early.
   */
  14: {message:"SubscriptionPastDue"},
  /**
   * A proposer has reached the maximum allowed concurrent active proposals
   * or is within the proposer cooldown window.
   */
  15: {message:"ProposerCooldown"},
  /**
   * A seller's release request is waiting out its review window, so the
   * buyer cannot take the funds back by refunding. The buyer can approve
   * the release or raise a dispute instead. Kept distinct from
   * [`ForgeError::InvalidInput`] so a wallet can explain why the refund
   * was refused and offer the dispute path.
   */
  16: {message:"ReleasePending"},
  /**
   * The current lifecycle state does not allow the operation.
   */
  17: {message:"InvalidState"},
  /**
   * A tranche index passed to a per-tranche vesting operation is outside
   * the schedule's tranche table; inspect the recorded tranche count and
   * retry with a valid zero-based index.
   */
  18: {message:"TrancheIndexOutOfRange"},
  /**
   * The selected arbiter is not in the external arbiter registry (never
   * registered, or since removed). Kept distinct from
   * [`ForgeError::NotFound`] so a wallet can prompt for a different arbiter.
   */
  19: {message:"ArbiterNotRegistered"},
  /**
   * The arbiter is already present in the external arbiter registry.
   */
  20: {message:"ArbiterAlreadyRegistered"},
  /**
   * A proposer does not have enough effective voting power to create a proposal.
   */
  21: {message:"InsufficientProposerPower"},
  /**
   * A succeeded proposal was not executed within its configured grace period.
   */
  22: {message:"ProposalExpired"}
}

export interface Client {
  /**
   * Construct and simulate a claim transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Claim the vested-but-unclaimed amount.
   *
   * Requires the beneficiary. Works for every schedule kind — the id
   * resolves to a linear, discrete-tranche, or cliffed-tranche record and
   * the matching math runs. Returns exactly what vested since the last
   * claim (or `0` when nothing is claimable), so repeated claims can never
   * overpay or underpay. On a `Revoked` linear schedule only the amount
   * frozen at revocation is payable; a drained revoked schedule claims `0`
   * with no transfer.
   *
   * Ordering: the SEP-41 transfer runs **before** the schedule write —
   * see the module docs. A zero-claim call returns before either.
   */
  claim: ({schedule_id}: {schedule_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<i128>>>

  /**
   * Construct and simulate a revoke transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Revoke a linear schedule before completion and permanently stop
   * further vesting.
   *
   * Transitions `Locked | Vesting -> Revoked` and freezes the vested
   * amount at this ledger timestamp into `revoked_vested`: `claim`
   * afterwards succeeds only up to that amount, and `claimable` returns
   * `0` once it is claimed. Pure state-machine logic — no tokens move at
   * revocation. Requires the `funder` recorded at creation; the
   * beneficiary cannot revoke.
   *
   * # Errors
   *
   * * [`ForgeError::NotFound`] — no linear schedule with this id (a
   * tranche id is `NotFound` here).
   * * [`ForgeError::InvalidInput`] — the schedule is `Completed` or
   * already `Revoked`; double-revoke is impossible.
   * * [`ForgeError::Unauthorized`] — the funder authorization is missing
   * or invalid (a non-funder caller is rejected at the host).
   */
  revoke: ({schedule_id}: {schedule_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a migrate transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  migrate: ({admin}: {admin: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a upgrade transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  upgrade: ({admin, wasm_hash, target_version}: {admin: string, wasm_hash: Buffer, target_version: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a claim_for transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Claim for an explicit beneficiary, including a frozen former balance.
   */
  claim_for: ({schedule_id, beneficiary}: {schedule_id: u64, beneficiary: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<i128>>>

  /**
   * Construct and simulate a claimable transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Amount currently claimable (read-only view; no state change).
   *
   * On a `Revoked` linear schedule this is the frozen vested amount minus
   * what has been claimed — `0` once that amount is claimed.
   */
  claimable: ({schedule_id}: {schedule_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<i128>>>

  /**
   * Construct and simulate a touch_ttl transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Extend the persistent TTL of a schedule without changing its business
   * state (permissionless keeper entrypoint). Covers linear and tranche
   * schedules of either storage generation; an unknown or expired id is
   * [`ForgeError::NotFound`].
   */
  touch_ttl: ({schedule_id}: {schedule_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_status transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the current lifecycle status (read-only view).
   *
   * The status is derived from the ledger time and claimed amount rather
   * than the stored field, so it is always current between claims. A
   * revoked schedule reports `Revoked` regardless of ledger time.
   */
  get_status: ({schedule_id}: {schedule_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<VestingStatus>>>

  /**
   * Construct and simulate a get_schedule transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the full linear schedule record (read-only view; no state
   * change).
   *
   * Mirrors `get_tranche_schedule`: the stored record, unchanged. A
   * tranche id is `NotFound` here; use `get_tranche_schedule` for those.
   */
  get_schedule: ({schedule_id}: {schedule_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<VestingSchedule>>>

  /**
   * Construct and simulate a claim_tranche transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Claim only one tranche of a cliffed-tranche schedule.
   *
   * Requires the current beneficiary. Pays that tranche's vested-but-
   * unclaimed amount and leaves every other tranche untouched; emits
   * [`events::TrancheClaimed`] when a non-zero amount is paid.
   */
  claim_tranche: ({schedule_id, tranche_index}: {schedule_id: u64, tranche_index: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Result<i128>>>

  /**
   * Construct and simulate a claimable_for transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Amount currently claimable by the explicit beneficiary.
   */
  claimable_for: ({schedule_id, beneficiary}: {schedule_id: u64, beneficiary: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<i128>>>

  /**
   * Construct and simulate a cancel_upgrade transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  cancel_upgrade: ({admin}: {admin: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a refund_revoked transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Refund the unvested remainder of a revoked linear schedule to its
   * funder and return the amount transferred.
   *
   * The refundable amount is `total_amount - revoked_vested -
   * already_refunded`, computed with checked arithmetic. The SEP-41
   * transfer runs before the refunded total is written, so a failed
   * transfer records nothing. When nothing is refundable the call returns
   * `0` without a transfer, a write, or an event, so repeating it can never
   * pay twice.
   *
   * # Errors
   *
   * * [`ForgeError::NotFound`] — no linear schedule with this id.
   * * [`ForgeError::InvalidInput`] — the schedule is not `Revoked`.
   * * [`ForgeError::ArithmeticOverflow`] — the refundable amount does not
   * fit the recorded totals.
   * * [`ForgeError::TokenTransferFailed`] — the token rejected the refund.
   */
  refund_revoked: ({schedule_id}: {schedule_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<i128>>>

  /**
   * Construct and simulate a create_schedule transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Create a new vesting schedule and return its stable id.
   *
   * Requires `total_amount > 0`, `duration > 0`, `cliff <= duration`, and
   * `funder != beneficiary`. The beneficiary and the funder are both
   * authorized, and `total_amount` is transferred from the funder into the
   * contract before the schedule is recorded (transfer before state, as in
   * `create_schedules_batch`). The funder is the only party that may later
   * revoke or reassign the schedule.
   */
  create_schedule: ({funder, beneficiary, token, total_amount, cliff, duration}: {funder: string, beneficiary: string, token: string, total_amount: i128, cliff: u64, duration: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<u64>>>

  /**
   * Construct and simulate a pending_upgrade transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  pending_upgrade: (options?: MethodOptions) => Promise<AssembledTransaction<Option<u32>>>

  /**
   * Construct and simulate a preview_tranche transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Alias for [`preview_claimable`](Self::preview_claimable).
   */
  preview_tranche: ({schedule_id}: {schedule_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<TranchePreview>>>

  /**
   * Construct and simulate a storage_version transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  storage_version: (options?: MethodOptions) => Promise<AssembledTransaction<u32>>

  /**
   * Construct and simulate a claimable_tranche transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Amount currently claimable from one tranche (read-only view).
   */
  claimable_tranche: ({schedule_id, tranche_index}: {schedule_id: u64, tranche_index: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Result<i128>>>

  /**
   * Construct and simulate a preview_claimable transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read-only preview of claimable tokens and next unlock timestamp.
   *
   * Matches the amount `claim` would transfer at the same ledger time.
   * Completed and revoked schedules return documented terminal values:
   * `next_unlock_timestamp: None`, with `claimable: 0` for completed schedules
   * and the remaining frozen balance (or `0`) for revoked schedules.
   */
  preview_claimable: ({schedule_id}: {schedule_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<TranchePreview>>>

  /**
   * Construct and simulate a accept_reassignment transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Accept a proposed reassignment.
   *
   * Only the pending beneficiary can accept.
   */
  accept_reassignment: ({schedule_id}: {schedule_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a cancel_reassignment transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Cancel a pending reassignment proposal.
   *
   * Requires funder authorization. Clears the pending proposal.
   */
  cancel_reassignment: ({schedule_id}: {schedule_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_schedule_status transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the derived status summary of a linear schedule, exposing the
   * configured cliff duration and cliff timestamp alongside live claimable
   * and claimed amounts (read-only view).
   */
  get_schedule_status: ({schedule_id}: {schedule_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<ScheduleStatus>>>

  /**
   * Construct and simulate a pending_beneficiary transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the currently proposed pending beneficiary for `schedule_id`.
   */
  pending_beneficiary: ({schedule_id}: {schedule_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<Option<string>>>>

  /**
   * Construct and simulate a get_tranche_schedule transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the full tranche schedule record, unlock table included
   * (read-only view; no state change).
   */
  get_tranche_schedule: ({schedule_id}: {schedule_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<TrancheSchedule>>>

  /**
   * Construct and simulate a propose_reassignment transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Propose reassignment with funder authorization and store a pending beneficiary.
   *
   * * [`ForgeError::NotFound`] — no linear schedule with this id.
   * * [`ForgeError::InvalidInput`] — the schedule is completed or revoked,
   * or the new beneficiary is already the current beneficiary or funder.
   * * [`ForgeError::Unauthorized`] — the funder's authorization is missing or invalid.
   */
  propose_reassignment: ({schedule_id, new_beneficiary}: {schedule_id: u64, new_beneficiary: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a reassign_beneficiary transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Reassign only a linear schedule's unvested balance.
   *
   * The old beneficiary's vested-but-unclaimed amount is frozen under a
   * schedule-scoped claim key; cliff and duration remain unchanged.
   *
   * # Errors
   *
   * * [`ForgeError::NotFound`] — no linear schedule with this id.
   * * [`ForgeError::InvalidInput`] — the schedule is completed or revoked,
   * or the new beneficiary is already the current beneficiary or funder.
   * * [`ForgeError::Unauthorized`] — the funder's authorization is missing
   * or invalid.
   */
  reassign_beneficiary: ({schedule_id, new_beneficiary}: {schedule_id: u64, new_beneficiary: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a schedules_for_funder transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * List schedule IDs in creation order for the recorded funder.
   */
  schedules_for_funder: ({funder, offset, limit}: {funder: string, offset: u32, limit: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Result<Array<u64>>>>

  /**
   * Construct and simulate a create_schedules_batch transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Create multiple linear vesting schedules in one atomic call.
   *
   * See the trait documentation for the validation, funding, and event
   * semantics.
   */
  create_schedules_batch: ({funder, schedules}: {funder: string, schedules: Array<CreateScheduleArgs>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<Array<u64>>>>

  /**
   * Construct and simulate a create_tranche_schedule transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Create a new tranche vesting schedule and return its stable id.
   *
   * The funder authorizes the call and the table's total is transferred
   * from it into the contract before anything is recorded (mirroring
   * `create_schedule`); it is the only address that may later revoke the
   * schedule.
   * `tranches` is the unlock table, ordered by strictly increasing
   * `unlock_at` offsets in seconds from the creation timestamp. Requires a
   * non-empty table of at most [`MAX_TRANCHES`] entries, every
   * `amount > 0`, a cumulative sum that fits in `i128`, and
   * `funder != beneficiary`; the table is then stored once and treated as
   * immutable. The beneficiary is authorized at creation time, mirroring
   * `create_schedule`.
   *
   * A first tranche at `unlock_at == 0` is allowed: it unlocks at the
   * creation timestamp, the "TGE tranche" of a typical grant agreement.
   */
  create_tranche_schedule: ({funder, beneficiary, token, tranches}: {funder: string, beneficiary: string, token: string, tranches: Array<Tranche>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<u64>>>

  /**
   * Construct and simulate a revoke_tranche_schedule transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Revoke a tranche schedule before all tranches have unlocked, refund
   * the locked remainder to the funder, and permanently stop further
   * unlocks.
   *
   * Transitions `Locked | Vesting -> Revoked`, freezes the cumulative
   * unlocked amount at the revocation ledger timestamp in
   * `revoked_unlocked`, transfers `total_amount - revoked_unlocked` to the
   * funder before writing storage (transfer-before-state), and records the
   * refunded amount in `refunded_amount`.
   *
   * # Errors
   *
   * * [`ForgeError::NotFound`] — no tranche schedule with this id.
   * * [`ForgeError::InvalidInput`] — the schedule is `Completed`, already
   * `Revoked`, or every tranche has already unlocked.
   * * [`ForgeError::ArithmeticOverflow`] — checked balance subtraction
   * failed.
   * * [`ForgeError::TokenTransferFailed`] — the token contract rejected
   * the refund; the schedule is left unchanged.
   */
  revoke_tranche_schedule: ({schedule_id}: {schedule_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<i128>>>

  /**
   * Construct and simulate a schedules_for_beneficiary transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * List schedule IDs in creation order for the current beneficiary.
   */
  schedules_for_beneficiary: ({beneficiary, offset, limit}: {beneficiary: string, offset: u32, limit: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Result<Array<u64>>>>

  /**
   * Construct and simulate a get_tranche_vesting_schedule transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the full cliffed-tranche schedule record (read-only view).
   */
  get_tranche_vesting_schedule: ({schedule_id}: {schedule_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<TrancheVestingSchedule>>>

  /**
   * Construct and simulate a create_tranche_vesting_schedule transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Create a cliffed-tranche vesting schedule and return its stable id.
   *
   * Each tranche vests independently: linear from its own `cliff` to its
   * own `duration`, both offsets in seconds from creation. The funder and
   * beneficiary authorize creation, the funder pays the table's total into
   * custody before the record is written, and the id comes from the shared
   * counter. Emits [`events::TrancheVestingCreated`].
   */
  create_tranche_vesting_schedule: ({funder, beneficiary, token, tranches}: {funder: string, beneficiary: string, token: string, tranches: Array<VestingTranche>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<u64>>>

}
export class Client extends ContractClient {
  static async deploy<T = Client>(
        /** Constructor/Initialization Args for the contract's `__constructor` method */
        {admin}: {admin: string},
    /** Options for initializing a Client as well as for calling a method, with extras specific to deploying. */
    options: MethodOptions &
      Omit<ContractClientOptions, "contractId"> & {
        /** The hash of the Wasm blob, which must already be installed on-chain. */
        wasmHash: Buffer | string;
        /** Salt used to generate the contract's ID. Passed through to {@link Operation.createCustomContract}. Default: random. */
        salt?: Buffer | Uint8Array;
        /** The format used to decode `wasmHash`, if it's provided as a string. */
        format?: "hex" | "base64";
      }
  ): Promise<AssembledTransaction<T>> {
    return ContractClient.deploy({admin}, options)
  }
  constructor(public readonly options: ContractClientOptions) {
    super(
      new ContractSpec([ "AAAAAQAAARdBcmd1bWVudHMgZm9yIGNyZWF0aW5nIGEgc2luZ2xlIGxpbmVhciB2ZXN0aW5nIHNjaGVkdWxlIHZpYQpbYGNyZWF0ZV9zY2hlZHVsZXNfYmF0Y2hgXShTZWxmOjpjcmVhdGVfc2NoZWR1bGVzX2JhdGNoKS4KCk1pcnJvcnMgdGhlIHNjYWxhciBhcmd1bWVudHMgb2YgW2BjcmVhdGVfc2NoZWR1bGVgXShTZWxmOjpjcmVhdGVfc2NoZWR1bGUpCnNvIGEgYmF0Y2ggb2YgaWRlbnRpY2FsLXNoYXBlZCBncmFudHMgY2FuIGJlIHZhbGlkYXRlZCBhbmQgZnVuZGVkIGluIG9uZQphdG9taWMgY2FsbC4AAAAAAAAAABJDcmVhdGVTY2hlZHVsZUFyZ3MAAAAAAAUAAAAfUmVjaXBpZW50IG9mIHRoZSB2ZXN0ZWQgdG9rZW5zLgAAAAALYmVuZWZpY2lhcnkAAAAAEwAAADZTZWNvbmRzIGFmdGVyIGBzdGFydGAgYXQgd2hpY2ggY2xhaW1zIGJlY29tZSBwb3NzaWJsZS4AAAAAAAVjbGlmZgAAAAAAAAYAAAA8U2Vjb25kcyBhZnRlciBgc3RhcnRgIGF0IHdoaWNoIHRoZSBzY2hlZHVsZSBpcyBmdWxseSB2ZXN0ZWQuAAAACGR1cmF0aW9uAAAABgAAACtUb2tlbiBjb250cmFjdCB3aG9zZSBiYWxhbmNlIGlzIGRyYXduIGRvd24uAAAAAAV0b2tlbgAAAAAAABMAAAA9VG90YWwgYW1vdW50IHRvIHZlc3QgbGluZWFybHkgYmV0d2VlbiBgY2xpZmZgIGFuZCBgZHVyYXRpb25gLgAAAAAAAAx0b3RhbF9hbW91bnQAAAAL",
        "AAAAAQAAAIFSZWFkLW9ubHkgc3RhdHVzIHN1bW1hcnkgZm9yIGEgbGluZWFyIHZlc3Rpbmcgc2NoZWR1bGUsIGV4cG9zaW5nIGl0cwpjb25maWd1cmVkIGNsaWZmIGFsb25nc2lkZSBsaXZlIGFjY3J1YWwgYW5kIGxpZmVjeWNsZSBzdGF0ZS4AAAAAAAAAAAAADlNjaGVkdWxlU3RhdHVzAAAAAAAIAAAANUFtb3VudCBjdXJyZW50bHkgY2xhaW1hYmxlIGJ5IHRoZSBhY3RpdmUgYmVuZWZpY2lhcnkuAAAAAAAACWNsYWltYWJsZQAAAAAAAAsAAAA1VG90YWwgYW1vdW50IGNsYWltZWQgc28gZmFyIGFjcm9zcyBhbGwgYmVuZWZpY2lhcmllcy4AAAAAAAAHY2xhaW1lZAAAAAALAAAAUkNvbmZpZ3VyZWQgY2xpZmYgb2Zmc2V0IGluIHNlY29uZHMgZnJvbSBgc3RhcnRgIChgMGAgd2hlbiBubyBjbGlmZiBpcyBjb25maWd1cmVkKS4AAAAAAAVjbGlmZgAAAAAAAAYAAABEQWJzb2x1dGUgbGVkZ2VyIHRpbWVzdGFtcCBhdCB3aGljaCB0aGUgY2xpZmYgZW5kcyAoYHN0YXJ0ICsgY2xpZmZgKS4AAAAPY2xpZmZfdGltZXN0YW1wAAAAAAYAAAAwVG90YWwgc2NoZWR1bGUgZHVyYXRpb24gaW4gc2Vjb25kcyBmcm9tIGBzdGFydGAuAAAACGR1cmF0aW9uAAAABgAAADhMZWRnZXIgdGltZXN0YW1wIGF0IHdoaWNoIHZlc3RpbmcgYmVnYW4gKGNyZWF0aW9uIHRpbWUpLgAAAAVzdGFydAAAAAAAAAYAAABOQ3VycmVudCBkZXJpdmVkIGxpZmVjeWNsZSBzdGF0ZSAoYExvY2tlZGAsIGBWZXN0aW5nYCwgYENvbXBsZXRlZGAsIGBSZXZva2VkYCkuAAAAAAAGc3RhdHVzAAAAAAfQAAAADVZlc3RpbmdTdGF0dXMAAAAAAAAnVG90YWwgdG9rZW4gYWxsb2NhdGlvbiBvZiB0aGUgc2NoZWR1bGUuAAAAAAx0b3RhbF9hbW91bnQAAAAL",
        "AAAAAQAAAOFPbmUgZW50cnkgb2YgYSB0cmFuY2hlIHNjaGVkdWxlJ3MgdW5sb2NrIHRhYmxlOiBhbiBhbW91bnQgdGhhdCBiZWNvbWVzCmNsYWltYWJsZSBhdCBhIGZpeGVkIG9mZnNldCBmcm9tIHRoZSBzY2hlZHVsZSBzdGFydC4KCkEgZ3JhbnQgYWdyZWVtZW50J3MgIjI1JSBhdCBUR0UsIDI1JSBhdCArNiBtb250aHMsIDUwJSBhdCArMTIgbW9udGhzIgppcyB0aHJlZSBvZiB0aGVzZSwgbm90IGEgcmFtcC4AAAAAAAAAAAAAB1RyYW5jaGUAAAAAAgAAADVBbW91bnQgdGhhdCB1bmxvY2tzIGF0IGB1bmxvY2tfYXRgOyBtdXN0IGJlIHBvc2l0aXZlLgAAAAAAAAZhbW91bnQAAAAAAAsAAACWU2Vjb25kcyBhZnRlciBgc3RhcnRgIGF0IHdoaWNoIHRoaXMgdHJhbmNoZSB1bmxvY2tzLiBDb21wYXJlZCBhcyBhbgpvZmZzZXQsIHNvIGB1NjQ6Ok1BWGAgaXMgYSB2YWxpZCAobmV2ZXItcmVhY2hlZCkgYm91bmRhcnkgcmF0aGVyIHRoYW4KYW4gb3ZlcmZsb3cuAAAAAAAJdW5sb2NrX2F0AAAAAAAABg==",
        "AAAAAQAAADZQcmV2aWV3IG9mIGNsYWltYWJsZSB0b2tlbnMgYW5kIHRyYW5jaGUvdW5sb2NrIHRpbWluZy4AAAAAAAAAAAAOVHJhbmNoZVByZXZpZXcAAAAAAAMAAAAtQW1vdW50IGNsYWltYWJsZSBhdCB0aGUgZXZhbHVhdGlvbiB0aW1lc3RhbXAuAAAAAAAACWNsYWltYWJsZQAAAAAAAAsAAAA0TGVkZ2VyIHRpbWVzdGFtcCBhdCB3aGljaCB0aGUgcHJldmlldyB3YXMgZXZhbHVhdGVkLgAAABNldmFsdWF0ZWRfdGltZXN0YW1wAAAAAAYAAABWTGVkZ2VyIHRpbWVzdGFtcCBvZiB0aGUgbmV4dCB1bmxvY2sgYm91bmRhcnksIG9yIGBOb25lYCBpZiBmdWxseSB1bmxvY2tlZCBvciB0ZXJtaW5hbC4AAAAAABVuZXh0X3VubG9ja190aW1lc3RhbXAAAAAAAAPoAAAABg==",
        "AAAAAQAAAuFBIHZlc3Rpbmcgc2NoZWR1bGUgd2hvc2UgdW5sb2NrIHRhYmxlIGlzIGFuIGV4cGxpY2l0IGxpc3Qgb2YgdHJhbmNoZXMKaW5zdGVhZCBvZiBhIGNsaWZmLXBsdXMtcmFtcC4KCkEgc2VwYXJhdGUgcmVjb3JkIGZyb20gW2BWZXN0aW5nU2NoZWR1bGVgXSBvbiBwdXJwb3NlOiB0aGUgbGluZWFyIHJlY29yZCdzCndpcmUgc2hhcGUgc3RheXMgdW50b3VjaGVkLCBhbmQgdGhlIHR3byBraW5kcyBzaXQgdW5kZXIgZGlzdGluY3QKYERhdGFLZXlgIHZhcmlhbnRzIHdoaWxlIHNoYXJpbmcgb25lIG1vbm90b25pYyBpZCBjb3VudGVyLgoKIyMgUmV2b2NhdGlvbgoKYHJldm9rZV90cmFuY2hlX3NjaGVkdWxlYCBmcmVlemVzIHRoZSBjdW11bGF0aXZlIHVubG9ja2VkIGFtb3VudCBhdCB0aGUKcmV2b2NhdGlvbiBsZWRnZXIgdGltZXN0YW1wIGluIGByZXZva2VkX3VubG9ja2VkYCwgcmVmdW5kcyB0aGUgbG9ja2VkCnJlbWFpbmRlciB0byBgZnVuZGVyYCBpbiB0aGUgc2FtZSBjYWxsLCBhbmQgcmVjb3JkcyB0aGF0IHJlZnVuZGVkIHRvdGFsIGluCmByZWZ1bmRlZF9hbW91bnRgLiBUcmFuY2hlcyBhbHJlYWR5IHVubG9ja2VkIHJlbWFpbiBjbGFpbWFibGUgYnkKYGJlbmVmaWNpYXJ5YDsgbm8gZnVydGhlciB0cmFuY2hlcyB1bmxvY2ssIGFuZCBjbGFpbWluZyBvbmNlIHRoZSB1bmxvY2tlZApiYWxhbmNlIGlzIGRyYWluZWQgaXMgcmVqZWN0ZWQgd2l0aCBbYEZvcmdlRXJyb3I6OkludmFsaWRJbnB1dGBdLgAAAAAAAAAAAAAPVHJhbmNoZVNjaGVkdWxlAAAAAAoAAAAhUmVjaXBpZW50IG9mIHRoZSB1bmxvY2tlZCB0b2tlbnMuAAAAAAAAC2JlbmVmaWNpYXJ5AAAAABMAAAAqQW1vdW50IGFscmVhZHkgY2xhaW1lZCBieSB0aGUgYmVuZWZpY2lhcnkuAAAAAAAHY2xhaW1lZAAAAAALAAAAq1BhcnR5IHRoYXQgZnVuZGVkIHRoZSBncmFudDsgdGhlIG9ubHkgYWRkcmVzcyB0aGF0IG1heSBjYWxsCmByZXZva2VfdHJhbmNoZV9zY2hlZHVsZWAuIEF1dGhvcml6ZXMgY3JlYXRpb24gYW5kIHBheXMgdGhlIHRvdGFsIGluLAptaXJyb3JpbmcgdGhlIGxpbmVhciBgZnVuZGVyYCBjb252ZW50aW9uLgAAAAAGZnVuZGVyAAAAAAATAAAATExvY2tlZCByZW1haW5kZXIgcmVmdW5kZWQgdG8gdGhlIGZ1bmRlciB1cG9uIHJldm9jYXRpb24gKGAwYCB1bnRpbApyZXZva2VkKS4AAAAPcmVmdW5kZWRfYW1vdW50AAAAAAsAAADCVW5sb2NrZWQgYW1vdW50IGZyb3plbiBhdCB0aGUgcmV2b2NhdGlvbiBsZWRnZXIgdGltZXN0YW1wIChgU29tZWAKZXhhY3RseSB3aGVuIGBzdGF0dXNgIGlzIGBSZXZva2VkYCkuIGBjbGFpbWFibGVgIGFmdGVyIHJldm9jYXRpb24KcmV0dXJucyBgcmV2b2tlZF91bmxvY2tlZCAtIGNsYWltZWRgOyBub3RoaW5nIGZ1cnRoZXIgdW5sb2Nrcy4AAAAAABByZXZva2VkX3VubG9ja2VkAAAD6AAAAAsAAABHTGVkZ2VyIHRpbWVzdGFtcCB0aGUgdHJhbmNoZSBvZmZzZXRzIGFyZSBtZWFzdXJlZCBmcm9tIChjcmVhdGlvbgp0aW1lKS4AAAAABXN0YXJ0AAAAAAAABgAAABhDdXJyZW50IGxpZmVjeWNsZSBzdGF0ZS4AAAAGc3RhdHVzAAAAAAfQAAAADVZlc3RpbmdTdGF0dXMAAAAAAAArVG9rZW4gY29udHJhY3Qgd2hvc2UgYmFsYW5jZSBpcyBkcmF3biBkb3duLgAAAAAFdG9rZW4AAAAAAAATAAAARFN1bSBvZiBldmVyeSB0cmFuY2hlIGFtb3VudDsgdGhlIGFtb3VudCB1bmxvY2tlZCBhdCB0aGUgbGFzdCB1bmxvY2suAAAADHRvdGFsX2Ftb3VudAAAAAsAAAB0VGhlIGltbXV0YWJsZSB1bmxvY2sgdGFibGUsIG9yZGVyZWQgYnkgc3RyaWN0bHkgaW5jcmVhc2luZwpgdW5sb2NrX2F0YC4gTm9uLWVtcHR5IGFuZCBhdCBtb3N0IFtgTUFYX1RSQU5DSEVTYF0gbG9uZy4AAAAIdHJhbmNoZXMAAAPqAAAH0AAAAAdUcmFuY2hlAA==",
        "AAAAAQAAAShBIHZlc3Rpbmcgc2NoZWR1bGUgbWFkZSBvZiBpbmRlcGVuZGVudCBjbGlmZi1wbHVzLXJhbXAgdHJhbmNoZXMuCgpTaGFyZXMgdGhlIG1vbm90b25pYyBpZCBzcGFjZSB3aXRoIHRoZSBsaW5lYXIgYW5kIGRpc2NyZXRlLXRyYW5jaGUKc2NoZWR1bGVzIHVuZGVyIGl0cyBvd24gcGVyc2lzdGVudCBrZXkuIGB0cmFuY2hlX2NsYWltZWRbaV1gIHRyYWNrcyB3aGF0CmhhcyBiZWVuIHBhaWQgb3V0IG9mIGB0cmFuY2hlc1tpXWAsIHNvIHBlci10cmFuY2hlIGFuZCBhZ2dyZWdhdGUgY2xhaW1zCnJlY29uY2lsZSBleGFjdGx5LgAAAAAAAAAWVHJhbmNoZVZlc3RpbmdTY2hlZHVsZQAAAAAACgAAACNDdXJyZW50IHJlY2lwaWVudCBvZiB2ZXN0ZWQgdG9rZW5zLgAAAAALYmVuZWZpY2lhcnkAAAAAEwAAAC5Ub3RhbCBhbW91bnQgYWxyZWFkeSBwYWlkIGFjcm9zcyBhbGwgdHJhbmNoZXMuAAAAAAAHY2xhaW1lZAAAAAALAAAAHFBhcnR5IHRoYXQgZnVuZGVkIHRoZSBncmFudC4AAAAGZnVuZGVyAAAAAAATAAAAYVZlc3RlZCBhbW91bnQgZnJvemVuIGF0IHJldm9jYXRpb24gKGBOb25lYDsgcmV2b2NhdGlvbiByZW1haW5zIGxpbmVhcgphbmQgZGlzY3JldGUtdHJhbmNoZSBvbmx5KS4AAAAAAAAOcmV2b2tlZF92ZXN0ZWQAAAAAA+gAAAALAAAARExlZGdlciB0aW1lc3RhbXAgdGhlIHRyYW5jaGUgY2xpZmZzIGFuZCBkdXJhdGlvbnMgYXJlIG1lYXN1cmVkIGZyb20uAAAABXN0YXJ0AAAAAAAABgAAABhDdXJyZW50IGxpZmVjeWNsZSBzdGF0ZS4AAAAGc3RhdHVzAAAAAAfQAAAADVZlc3RpbmdTdGF0dXMAAAAAAAArVG9rZW4gY29udHJhY3Qgd2hvc2UgYmFsYW5jZSBpcyBkcmF3biBkb3duLgAAAAAFdG9rZW4AAAAAAAATAAAAHFN1bSBvZiBldmVyeSB0cmFuY2hlIGFtb3VudC4AAAAMdG90YWxfYW1vdW50AAAACwAAAENDdW11bGF0aXZlIGFtb3VudCBhbHJlYWR5IGNsYWltZWQgZnJvbSBlYWNoIHRyYW5jaGUsIGluZGV4ZWQgYWxpa2UuAAAAAA90cmFuY2hlX2NsYWltZWQAAAAD6gAAAAsAAAAzSW1tdXRhYmxlIHBlci10cmFuY2hlIHNjaGVkdWxlcywgaW4gY3JlYXRpb24gb3JkZXIuAAAAAAh0cmFuY2hlcwAAA+oAAAfQAAAADlZlc3RpbmdUcmFuY2hlAAA=",
        "AAAAAQAAACBBIHNpbmdsZSB0b2tlbi12ZXN0aW5nIHNjaGVkdWxlLgAAAAAAAAAPVmVzdGluZ1NjaGVkdWxlAAAAAA0AAAAfUmVjaXBpZW50IG9mIHRoZSB2ZXN0ZWQgdG9rZW5zLgAAAAALYmVuZWZpY2lhcnkAAAAAEwAAAEFBbW91bnQgY2xhaW1lZCBieSB0aGUgY3VycmVudCBiZW5lZmljaWFyeSBkdXJpbmcgdGhpcyBhc3NpZ25tZW50LgAAAAAAABNiZW5lZmljaWFyeV9jbGFpbWVkAAAAAAsAAAAzVG90YWwgYW1vdW50IGFscmVhZHkgcGFpZCBhY3Jvc3MgYWxsIGJlbmVmaWNpYXJpZXMuAAAAAAdjbGFpbWVkAAAAAAsAAAA2U2Vjb25kcyBhZnRlciBgc3RhcnRgIGF0IHdoaWNoIGNsYWltcyBiZWNvbWUgcG9zc2libGUuAAAAAAAFY2xpZmYAAAAAAAAGAAAAPFNlY29uZHMgYWZ0ZXIgYHN0YXJ0YCBhdCB3aGljaCB0aGUgc2NoZWR1bGUgaXMgZnVsbHkgdmVzdGVkLgAAAAhkdXJhdGlvbgAAAAYAAABAUGFydHkgdGhhdCBmdW5kZWQgdGhlIGdyYW50OyB0aGUgb25seSBhZGRyZXNzIHRoYXQgbWF5IGByZXZva2VgLgAAAAZmdW5kZXIAAAAAABMAAAAvTnVtYmVyIG9mIHN1Y2Nlc3NmdWwgYmVuZWZpY2lhcnkgcmVhc3NpZ25tZW50cy4AAAAAEnJlYXNzaWdubWVudF9jb3VudAAAAAAABAAAADxBbW91bnQgdmVzdGVkIHdoZW4gdGhlIGN1cnJlbnQgYmVuZWZpY2lhcnkgYXNzaWdubWVudCBiZWdhbi4AAAATcmVhc3NpZ25tZW50X3Zlc3RlZAAAAAALAAAAa1Zlc3RlZCBhbW91bnQgZnJvemVuIGF0IHJldm9jYXRpb24gKGBTb21lYCBleGFjdGx5IHdoZW4gYHN0YXR1c2AgaXMKYFJldm9rZWRgKTsgYGNsYWltYCBwYXlzIG9ubHkgdXAgdG8gaXQuAAAAAA5yZXZva2VkX3Zlc3RlZAAAAAAD6AAAAAsAAAA5TGVkZ2VyIHRpbWVzdGFtcCBhdCB3aGljaCB2ZXN0aW5nIGJlZ2lucyAoY3JlYXRpb24gdGltZSkuAAAAAAAABXN0YXJ0AAAAAAAABgAAABhDdXJyZW50IGxpZmVjeWNsZSBzdGF0ZS4AAAAGc3RhdHVzAAAAAAfQAAAADVZlc3RpbmdTdGF0dXMAAAAAAAArVG9rZW4gY29udHJhY3Qgd2hvc2UgYmFsYW5jZSBpcyBkcmF3biBkb3duLgAAAAAFdG9rZW4AAAAAAAATAAAAPVRvdGFsIGFtb3VudCB0byB2ZXN0IGxpbmVhcmx5IGJldHdlZW4gYGNsaWZmYCBhbmQgYGR1cmF0aW9uYC4AAAAAAAAMdG90YWxfYW1vdW50AAAACw==",
        "AAAAAgAAACZMaWZlY3ljbGUgc3RhdGUgb2YgYSB2ZXN0aW5nIHNjaGVkdWxlLgAAAAAAAAAAAA1WZXN0aW5nU3RhdHVzAAAAAAAABAAAAAAAAAAiQmVmb3JlIHRoZSBjbGlmZiBoYXMgYmVlbiByZWFjaGVkLgAAAAAABkxvY2tlZAAAAAAAAAAAACxQYXN0IHRoZSBjbGlmZjsgdG9rZW5zIGFyZSB2ZXN0aW5nIGxpbmVhcmx5LgAAAAdWZXN0aW5nAAAAAAAAAAAZRnVsbHkgdmVzdGVkIGFuZCBjbGFpbWVkLgAAAAAAAAlDb21wbGV0ZWQAAAAAAAAAAAAAcVNjaGVkdWxlIHdhcyB0ZXJtaW5hdGVkIGJ5IHRoZSBmdW5kZXIgYmVmb3JlIGNvbXBsZXRpb247IHRoZSB2ZXN0ZWQKYW1vdW50IGF0IHRoZSByZXZvY2F0aW9uIHRpbWVzdGFtcCBpcyBmcm96ZW4uAAAAAAAAB1Jldm9rZWQA",
        "AAAAAQAAATdPbmUgaW5kZXBlbmRlbnRseSB2ZXN0ZWQgdHJhbmNoZTogYGFtb3VudGAgcmFtcHMgbGluZWFybHkgZnJvbSBgY2xpZmZgCnRvIGBkdXJhdGlvbmAsIGJvdGggb2Zmc2V0cyBpbiBzZWNvbmRzIGZyb20gdGhlIHNjaGVkdWxlIHN0YXJ0LgoKYGR1cmF0aW9uID4gMGAgYW5kIGBjbGlmZiA8PSBkdXJhdGlvbmA7IGBjbGlmZiA9PSBkdXJhdGlvbmAgdmVzdHMgdGhlIHdob2xlCmFtb3VudCBhdCBvbmNlIGF0IHRoZSBjbGlmZi4gRGlmZmVyZW50IHRyYW5jaGVzIG1heSBvdmVybGFwIG9yIGhhdmUKdW5yZWxhdGVkIGNsaWZmcyBhbmQgZHVyYXRpb25zLgAAAAAAAAAADlZlc3RpbmdUcmFuY2hlAAAAAAADAAAAOVRvdGFsIGFtb3VudCBiZWxvbmdpbmcgdG8gdGhpcyB0cmFuY2hlOyBtdXN0IGJlIHBvc2l0aXZlLgAAAAAAAAZhbW91bnQAAAAAAAsAAABGU2Vjb25kcyBhZnRlciB0aGUgc2NoZWR1bGUgc3RhcnQgYXQgd2hpY2ggdGhpcyB0cmFuY2hlIGJlZ2lucyB2ZXN0aW5nLgAAAAAABWNsaWZmAAAAAAAABgAAAEdTZWNvbmRzIGFmdGVyIHRoZSBzY2hlZHVsZSBzdGFydCBhdCB3aGljaCB0aGlzIHRyYW5jaGUgaXMgZnVsbHkgdmVzdGVkLgAAAAAIZHVyYXRpb24AAAAG",
        "AAAAAAAAAAAAAAANX19jb25zdHJ1Y3RvcgAAAAAAAAEAAAAAAAAABWFkbWluAAAAAAAAEwAAAAA=",
        "AAAAAAAAAElBY2NlcHQgYSBwcm9wb3NlZCByZWFzc2lnbm1lbnQuCgpPbmx5IHRoZSBwZW5kaW5nIGJlbmVmaWNpYXJ5IGNhbiBhY2NlcHQuAAAAAAAAE2FjY2VwdF9yZWFzc2lnbm1lbnQAAAAAAQAAAAAAAAALc2NoZWR1bGVfaWQAAAAABgAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAGRDYW5jZWwgYSBwZW5kaW5nIHJlYXNzaWdubWVudCBwcm9wb3NhbC4KClJlcXVpcmVzIGZ1bmRlciBhdXRob3JpemF0aW9uLiBDbGVhcnMgdGhlIHBlbmRpbmcgcHJvcG9zYWwuAAAAE2NhbmNlbF9yZWFzc2lnbm1lbnQAAAAAAQAAAAAAAAALc2NoZWR1bGVfaWQAAAAABgAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAAAAAAAOY2FuY2VsX3VwZ3JhZGUAAAAAAAEAAAAAAAAABWFkbWluAAAAAAAAEwAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAltDbGFpbSB0aGUgdmVzdGVkLWJ1dC11bmNsYWltZWQgYW1vdW50LgoKUmVxdWlyZXMgdGhlIGJlbmVmaWNpYXJ5LiBXb3JrcyBmb3IgZXZlcnkgc2NoZWR1bGUga2luZCDigJQgdGhlIGlkCnJlc29sdmVzIHRvIGEgbGluZWFyLCBkaXNjcmV0ZS10cmFuY2hlLCBvciBjbGlmZmVkLXRyYW5jaGUgcmVjb3JkIGFuZAp0aGUgbWF0Y2hpbmcgbWF0aCBydW5zLiBSZXR1cm5zIGV4YWN0bHkgd2hhdCB2ZXN0ZWQgc2luY2UgdGhlIGxhc3QKY2xhaW0gKG9yIGAwYCB3aGVuIG5vdGhpbmcgaXMgY2xhaW1hYmxlKSwgc28gcmVwZWF0ZWQgY2xhaW1zIGNhbiBuZXZlcgpvdmVycGF5IG9yIHVuZGVycGF5LiBPbiBhIGBSZXZva2VkYCBsaW5lYXIgc2NoZWR1bGUgb25seSB0aGUgYW1vdW50CmZyb3plbiBhdCByZXZvY2F0aW9uIGlzIHBheWFibGU7IGEgZHJhaW5lZCByZXZva2VkIHNjaGVkdWxlIGNsYWltcyBgMGAKd2l0aCBubyB0cmFuc2Zlci4KCk9yZGVyaW5nOiB0aGUgU0VQLTQxIHRyYW5zZmVyIHJ1bnMgKipiZWZvcmUqKiB0aGUgc2NoZWR1bGUgd3JpdGUg4oCUCnNlZSB0aGUgbW9kdWxlIGRvY3MuIEEgemVyby1jbGFpbSBjYWxsIHJldHVybnMgYmVmb3JlIGVpdGhlci4AAAAABWNsYWltAAAAAAAAAQAAAAAAAAALc2NoZWR1bGVfaWQAAAAABgAAAAEAAAPpAAAACwAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAEVDbGFpbSBmb3IgYW4gZXhwbGljaXQgYmVuZWZpY2lhcnksIGluY2x1ZGluZyBhIGZyb3plbiBmb3JtZXIgYmFsYW5jZS4AAAAAAAAJY2xhaW1fZm9yAAAAAAAAAgAAAAAAAAALc2NoZWR1bGVfaWQAAAAABgAAAAAAAAALYmVuZWZpY2lhcnkAAAAAEwAAAAEAAAPpAAAACwAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAPRDbGFpbSBvbmx5IG9uZSB0cmFuY2hlIG9mIGEgY2xpZmZlZC10cmFuY2hlIHNjaGVkdWxlLgoKUmVxdWlyZXMgdGhlIGN1cnJlbnQgYmVuZWZpY2lhcnkuIFBheXMgdGhhdCB0cmFuY2hlJ3MgdmVzdGVkLWJ1dC0KdW5jbGFpbWVkIGFtb3VudCBhbmQgbGVhdmVzIGV2ZXJ5IG90aGVyIHRyYW5jaGUgdW50b3VjaGVkOyBlbWl0cwpbYGV2ZW50czo6VHJhbmNoZUNsYWltZWRgXSB3aGVuIGEgbm9uLXplcm8gYW1vdW50IGlzIHBhaWQuAAAADWNsYWltX3RyYW5jaGUAAAAAAAACAAAAAAAAAAtzY2hlZHVsZV9pZAAAAAAGAAAAAAAAAA10cmFuY2hlX2luZGV4AAAAAAAABAAAAAEAAAPpAAAACwAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAL9BbW91bnQgY3VycmVudGx5IGNsYWltYWJsZSAocmVhZC1vbmx5IHZpZXc7IG5vIHN0YXRlIGNoYW5nZSkuCgpPbiBhIGBSZXZva2VkYCBsaW5lYXIgc2NoZWR1bGUgdGhpcyBpcyB0aGUgZnJvemVuIHZlc3RlZCBhbW91bnQgbWludXMKd2hhdCBoYXMgYmVlbiBjbGFpbWVkIOKAlCBgMGAgb25jZSB0aGF0IGFtb3VudCBpcyBjbGFpbWVkLgAAAAAJY2xhaW1hYmxlAAAAAAAAAQAAAAAAAAALc2NoZWR1bGVfaWQAAAAABgAAAAEAAAPpAAAACwAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAADdBbW91bnQgY3VycmVudGx5IGNsYWltYWJsZSBieSB0aGUgZXhwbGljaXQgYmVuZWZpY2lhcnkuAAAAAA1jbGFpbWFibGVfZm9yAAAAAAAAAgAAAAAAAAALc2NoZWR1bGVfaWQAAAAABgAAAAAAAAALYmVuZWZpY2lhcnkAAAAAEwAAAAEAAAPpAAAACwAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAD1BbW91bnQgY3VycmVudGx5IGNsYWltYWJsZSBmcm9tIG9uZSB0cmFuY2hlIChyZWFkLW9ubHkgdmlldykuAAAAAAAAEWNsYWltYWJsZV90cmFuY2hlAAAAAAAAAgAAAAAAAAALc2NoZWR1bGVfaWQAAAAABgAAAAAAAAANdHJhbmNoZV9pbmRleAAAAAAAAAQAAAABAAAD6QAAAAsAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAbVDcmVhdGUgYSBuZXcgdmVzdGluZyBzY2hlZHVsZSBhbmQgcmV0dXJuIGl0cyBzdGFibGUgaWQuCgpSZXF1aXJlcyBgdG90YWxfYW1vdW50ID4gMGAsIGBkdXJhdGlvbiA+IDBgLCBgY2xpZmYgPD0gZHVyYXRpb25gLCBhbmQKYGZ1bmRlciAhPSBiZW5lZmljaWFyeWAuIFRoZSBiZW5lZmljaWFyeSBhbmQgdGhlIGZ1bmRlciBhcmUgYm90aAphdXRob3JpemVkLCBhbmQgYHRvdGFsX2Ftb3VudGAgaXMgdHJhbnNmZXJyZWQgZnJvbSB0aGUgZnVuZGVyIGludG8gdGhlCmNvbnRyYWN0IGJlZm9yZSB0aGUgc2NoZWR1bGUgaXMgcmVjb3JkZWQgKHRyYW5zZmVyIGJlZm9yZSBzdGF0ZSwgYXMgaW4KYGNyZWF0ZV9zY2hlZHVsZXNfYmF0Y2hgKS4gVGhlIGZ1bmRlciBpcyB0aGUgb25seSBwYXJ0eSB0aGF0IG1heSBsYXRlcgpyZXZva2Ugb3IgcmVhc3NpZ24gdGhlIHNjaGVkdWxlLgAAAAAAAA9jcmVhdGVfc2NoZWR1bGUAAAAABgAAAAAAAAAGZnVuZGVyAAAAAAATAAAAAAAAAAtiZW5lZmljaWFyeQAAAAATAAAAAAAAAAV0b2tlbgAAAAAAABMAAAAAAAAADHRvdGFsX2Ftb3VudAAAAAsAAAAAAAAABWNsaWZmAAAAAAAABgAAAAAAAAAIZHVyYXRpb24AAAAGAAAAAQAAA+kAAAAGAAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAAItDcmVhdGUgbXVsdGlwbGUgbGluZWFyIHZlc3Rpbmcgc2NoZWR1bGVzIGluIG9uZSBhdG9taWMgY2FsbC4KClNlZSB0aGUgdHJhaXQgZG9jdW1lbnRhdGlvbiBmb3IgdGhlIHZhbGlkYXRpb24sIGZ1bmRpbmcsIGFuZCBldmVudApzZW1hbnRpY3MuAAAAABZjcmVhdGVfc2NoZWR1bGVzX2JhdGNoAAAAAAACAAAAAAAAAAZmdW5kZXIAAAAAABMAAAAAAAAACXNjaGVkdWxlcwAAAAAAA+oAAAfQAAAAEkNyZWF0ZVNjaGVkdWxlQXJncwAAAAAAAQAAA+kAAAPqAAAABgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAzJDcmVhdGUgYSBuZXcgdHJhbmNoZSB2ZXN0aW5nIHNjaGVkdWxlIGFuZCByZXR1cm4gaXRzIHN0YWJsZSBpZC4KClRoZSBmdW5kZXIgYXV0aG9yaXplcyB0aGUgY2FsbCBhbmQgdGhlIHRhYmxlJ3MgdG90YWwgaXMgdHJhbnNmZXJyZWQKZnJvbSBpdCBpbnRvIHRoZSBjb250cmFjdCBiZWZvcmUgYW55dGhpbmcgaXMgcmVjb3JkZWQgKG1pcnJvcmluZwpgY3JlYXRlX3NjaGVkdWxlYCk7IGl0IGlzIHRoZSBvbmx5IGFkZHJlc3MgdGhhdCBtYXkgbGF0ZXIgcmV2b2tlIHRoZQpzY2hlZHVsZS4KYHRyYW5jaGVzYCBpcyB0aGUgdW5sb2NrIHRhYmxlLCBvcmRlcmVkIGJ5IHN0cmljdGx5IGluY3JlYXNpbmcKYHVubG9ja19hdGAgb2Zmc2V0cyBpbiBzZWNvbmRzIGZyb20gdGhlIGNyZWF0aW9uIHRpbWVzdGFtcC4gUmVxdWlyZXMgYQpub24tZW1wdHkgdGFibGUgb2YgYXQgbW9zdCBbYE1BWF9UUkFOQ0hFU2BdIGVudHJpZXMsIGV2ZXJ5CmBhbW91bnQgPiAwYCwgYSBjdW11bGF0aXZlIHN1bSB0aGF0IGZpdHMgaW4gYGkxMjhgLCBhbmQKYGZ1bmRlciAhPSBiZW5lZmljaWFyeWA7IHRoZSB0YWJsZSBpcyB0aGVuIHN0b3JlZCBvbmNlIGFuZCB0cmVhdGVkIGFzCmltbXV0YWJsZS4gVGhlIGJlbmVmaWNpYXJ5IGlzIGF1dGhvcml6ZWQgYXQgY3JlYXRpb24gdGltZSwgbWlycm9yaW5nCmBjcmVhdGVfc2NoZWR1bGVgLgoKQSBmaXJzdCB0cmFuY2hlIGF0IGB1bmxvY2tfYXQgPT0gMGAgaXMgYWxsb3dlZDogaXQgdW5sb2NrcyBhdCB0aGUKY3JlYXRpb24gdGltZXN0YW1wLCB0aGUgIlRHRSB0cmFuY2hlIiBvZiBhIHR5cGljYWwgZ3JhbnQgYWdyZWVtZW50LgAAAAAAF2NyZWF0ZV90cmFuY2hlX3NjaGVkdWxlAAAAAAQAAAAAAAAABmZ1bmRlcgAAAAAAEwAAAAAAAAALYmVuZWZpY2lhcnkAAAAAEwAAAAAAAAAFdG9rZW4AAAAAAAATAAAAAAAAAAh0cmFuY2hlcwAAA+oAAAfQAAAAB1RyYW5jaGUAAAAAAQAAA+kAAAAGAAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAAY9DcmVhdGUgYSBjbGlmZmVkLXRyYW5jaGUgdmVzdGluZyBzY2hlZHVsZSBhbmQgcmV0dXJuIGl0cyBzdGFibGUgaWQuCgpFYWNoIHRyYW5jaGUgdmVzdHMgaW5kZXBlbmRlbnRseTogbGluZWFyIGZyb20gaXRzIG93biBgY2xpZmZgIHRvIGl0cwpvd24gYGR1cmF0aW9uYCwgYm90aCBvZmZzZXRzIGluIHNlY29uZHMgZnJvbSBjcmVhdGlvbi4gVGhlIGZ1bmRlciBhbmQKYmVuZWZpY2lhcnkgYXV0aG9yaXplIGNyZWF0aW9uLCB0aGUgZnVuZGVyIHBheXMgdGhlIHRhYmxlJ3MgdG90YWwgaW50bwpjdXN0b2R5IGJlZm9yZSB0aGUgcmVjb3JkIGlzIHdyaXR0ZW4sIGFuZCB0aGUgaWQgY29tZXMgZnJvbSB0aGUgc2hhcmVkCmNvdW50ZXIuIEVtaXRzIFtgZXZlbnRzOjpUcmFuY2hlVmVzdGluZ0NyZWF0ZWRgXS4AAAAAH2NyZWF0ZV90cmFuY2hlX3Zlc3Rpbmdfc2NoZWR1bGUAAAAABAAAAAAAAAAGZnVuZGVyAAAAAAATAAAAAAAAAAtiZW5lZmljaWFyeQAAAAATAAAAAAAAAAV0b2tlbgAAAAAAABMAAAAAAAAACHRyYW5jaGVzAAAD6gAAB9AAAAAOVmVzdGluZ1RyYW5jaGUAAAAAAAEAAAPpAAAABgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAM1SZWFkIHRoZSBmdWxsIGxpbmVhciBzY2hlZHVsZSByZWNvcmQgKHJlYWQtb25seSB2aWV3OyBubyBzdGF0ZQpjaGFuZ2UpLgoKTWlycm9ycyBgZ2V0X3RyYW5jaGVfc2NoZWR1bGVgOiB0aGUgc3RvcmVkIHJlY29yZCwgdW5jaGFuZ2VkLiBBCnRyYW5jaGUgaWQgaXMgYE5vdEZvdW5kYCBoZXJlOyB1c2UgYGdldF90cmFuY2hlX3NjaGVkdWxlYCBmb3IgdGhvc2UuAAAAAAAADGdldF9zY2hlZHVsZQAAAAEAAAAAAAAAC3NjaGVkdWxlX2lkAAAAAAYAAAABAAAD6QAAB9AAAAAPVmVzdGluZ1NjaGVkdWxlAAAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAK9SZWFkIHRoZSBkZXJpdmVkIHN0YXR1cyBzdW1tYXJ5IG9mIGEgbGluZWFyIHNjaGVkdWxlLCBleHBvc2luZyB0aGUKY29uZmlndXJlZCBjbGlmZiBkdXJhdGlvbiBhbmQgY2xpZmYgdGltZXN0YW1wIGFsb25nc2lkZSBsaXZlIGNsYWltYWJsZQphbmQgY2xhaW1lZCBhbW91bnRzIChyZWFkLW9ubHkgdmlldykuAAAAABNnZXRfc2NoZWR1bGVfc3RhdHVzAAAAAAEAAAAAAAAAC3NjaGVkdWxlX2lkAAAAAAYAAAABAAAD6QAAB9AAAAAOU2NoZWR1bGVTdGF0dXMAAAAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAPhSZWFkIHRoZSBjdXJyZW50IGxpZmVjeWNsZSBzdGF0dXMgKHJlYWQtb25seSB2aWV3KS4KClRoZSBzdGF0dXMgaXMgZGVyaXZlZCBmcm9tIHRoZSBsZWRnZXIgdGltZSBhbmQgY2xhaW1lZCBhbW91bnQgcmF0aGVyCnRoYW4gdGhlIHN0b3JlZCBmaWVsZCwgc28gaXQgaXMgYWx3YXlzIGN1cnJlbnQgYmV0d2VlbiBjbGFpbXMuIEEKcmV2b2tlZCBzY2hlZHVsZSByZXBvcnRzIGBSZXZva2VkYCByZWdhcmRsZXNzIG9mIGxlZGdlciB0aW1lLgAAAApnZXRfc3RhdHVzAAAAAAABAAAAAAAAAAtzY2hlZHVsZV9pZAAAAAAGAAAAAQAAA+kAAAfQAAAADVZlc3RpbmdTdGF0dXMAAAAAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAF9SZWFkIHRoZSBmdWxsIHRyYW5jaGUgc2NoZWR1bGUgcmVjb3JkLCB1bmxvY2sgdGFibGUgaW5jbHVkZWQKKHJlYWQtb25seSB2aWV3OyBubyBzdGF0ZSBjaGFuZ2UpLgAAAAAUZ2V0X3RyYW5jaGVfc2NoZWR1bGUAAAABAAAAAAAAAAtzY2hlZHVsZV9pZAAAAAAGAAAAAQAAA+kAAAfQAAAAD1RyYW5jaGVTY2hlZHVsZQAAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAD9SZWFkIHRoZSBmdWxsIGNsaWZmZWQtdHJhbmNoZSBzY2hlZHVsZSByZWNvcmQgKHJlYWQtb25seSB2aWV3KS4AAAAAHGdldF90cmFuY2hlX3Zlc3Rpbmdfc2NoZWR1bGUAAAABAAAAAAAAAAtzY2hlZHVsZV9pZAAAAAAGAAAAAQAAA+kAAAfQAAAAFlRyYW5jaGVWZXN0aW5nU2NoZWR1bGUAAAAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAAAAAAAHbWlncmF0ZQAAAAABAAAAAAAAAAVhZG1pbgAAAAAAABMAAAABAAAD6QAAAAIAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAEJSZWFkIHRoZSBjdXJyZW50bHkgcHJvcG9zZWQgcGVuZGluZyBiZW5lZmljaWFyeSBmb3IgYHNjaGVkdWxlX2lkYC4AAAAAABNwZW5kaW5nX2JlbmVmaWNpYXJ5AAAAAAEAAAAAAAAAC3NjaGVkdWxlX2lkAAAAAAYAAAABAAAD6QAAA+gAAAATAAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAAAAAAAAPcGVuZGluZ191cGdyYWRlAAAAAAAAAAABAAAD6AAAAAQ=",
        "AAAAAAAAAVNSZWFkLW9ubHkgcHJldmlldyBvZiBjbGFpbWFibGUgdG9rZW5zIGFuZCBuZXh0IHVubG9jayB0aW1lc3RhbXAuCgpNYXRjaGVzIHRoZSBhbW91bnQgYGNsYWltYCB3b3VsZCB0cmFuc2ZlciBhdCB0aGUgc2FtZSBsZWRnZXIgdGltZS4KQ29tcGxldGVkIGFuZCByZXZva2VkIHNjaGVkdWxlcyByZXR1cm4gZG9jdW1lbnRlZCB0ZXJtaW5hbCB2YWx1ZXM6CmBuZXh0X3VubG9ja190aW1lc3RhbXA6IE5vbmVgLCB3aXRoIGBjbGFpbWFibGU6IDBgIGZvciBjb21wbGV0ZWQgc2NoZWR1bGVzCmFuZCB0aGUgcmVtYWluaW5nIGZyb3plbiBiYWxhbmNlIChvciBgMGApIGZvciByZXZva2VkIHNjaGVkdWxlcy4AAAAAEXByZXZpZXdfY2xhaW1hYmxlAAAAAAAAAQAAAAAAAAALc2NoZWR1bGVfaWQAAAAABgAAAAEAAAPpAAAH0AAAAA5UcmFuY2hlUHJldmlldwAAAAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAADlBbGlhcyBmb3IgW2BwcmV2aWV3X2NsYWltYWJsZWBdKFNlbGY6OnByZXZpZXdfY2xhaW1hYmxlKS4AAAAAAAAPcHJldmlld190cmFuY2hlAAAAAAEAAAAAAAAAC3NjaGVkdWxlX2lkAAAAAAYAAAABAAAD6QAAB9AAAAAOVHJhbmNoZVByZXZpZXcAAAAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAXNQcm9wb3NlIHJlYXNzaWdubWVudCB3aXRoIGZ1bmRlciBhdXRob3JpemF0aW9uIGFuZCBzdG9yZSBhIHBlbmRpbmcgYmVuZWZpY2lhcnkuCgoqIFtgRm9yZ2VFcnJvcjo6Tm90Rm91bmRgXSDigJQgbm8gbGluZWFyIHNjaGVkdWxlIHdpdGggdGhpcyBpZC4KKiBbYEZvcmdlRXJyb3I6OkludmFsaWRJbnB1dGBdIOKAlCB0aGUgc2NoZWR1bGUgaXMgY29tcGxldGVkIG9yIHJldm9rZWQsCm9yIHRoZSBuZXcgYmVuZWZpY2lhcnkgaXMgYWxyZWFkeSB0aGUgY3VycmVudCBiZW5lZmljaWFyeSBvciBmdW5kZXIuCiogW2BGb3JnZUVycm9yOjpVbmF1dGhvcml6ZWRgXSDigJQgdGhlIGZ1bmRlcidzIGF1dGhvcml6YXRpb24gaXMgbWlzc2luZyBvciBpbnZhbGlkLgAAAAAUcHJvcG9zZV9yZWFzc2lnbm1lbnQAAAACAAAAAAAAAAtzY2hlZHVsZV9pZAAAAAAGAAAAAAAAAA9uZXdfYmVuZWZpY2lhcnkAAAAAEwAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAeZSZWFzc2lnbiBvbmx5IGEgbGluZWFyIHNjaGVkdWxlJ3MgdW52ZXN0ZWQgYmFsYW5jZS4KClRoZSBvbGQgYmVuZWZpY2lhcnkncyB2ZXN0ZWQtYnV0LXVuY2xhaW1lZCBhbW91bnQgaXMgZnJvemVuIHVuZGVyIGEKc2NoZWR1bGUtc2NvcGVkIGNsYWltIGtleTsgY2xpZmYgYW5kIGR1cmF0aW9uIHJlbWFpbiB1bmNoYW5nZWQuCgojIEVycm9ycwoKKiBbYEZvcmdlRXJyb3I6Ok5vdEZvdW5kYF0g4oCUIG5vIGxpbmVhciBzY2hlZHVsZSB3aXRoIHRoaXMgaWQuCiogW2BGb3JnZUVycm9yOjpJbnZhbGlkSW5wdXRgXSDigJQgdGhlIHNjaGVkdWxlIGlzIGNvbXBsZXRlZCBvciByZXZva2VkLApvciB0aGUgbmV3IGJlbmVmaWNpYXJ5IGlzIGFscmVhZHkgdGhlIGN1cnJlbnQgYmVuZWZpY2lhcnkgb3IgZnVuZGVyLgoqIFtgRm9yZ2VFcnJvcjo6VW5hdXRob3JpemVkYF0g4oCUIHRoZSBmdW5kZXIncyBhdXRob3JpemF0aW9uIGlzIG1pc3NpbmcKb3IgaW52YWxpZC4AAAAAABRyZWFzc2lnbl9iZW5lZmljaWFyeQAAAAIAAAAAAAAAC3NjaGVkdWxlX2lkAAAAAAYAAAAAAAAAD25ld19iZW5lZmljaWFyeQAAAAATAAAAAQAAA+kAAAACAAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAAvZSZWZ1bmQgdGhlIHVudmVzdGVkIHJlbWFpbmRlciBvZiBhIHJldm9rZWQgbGluZWFyIHNjaGVkdWxlIHRvIGl0cwpmdW5kZXIgYW5kIHJldHVybiB0aGUgYW1vdW50IHRyYW5zZmVycmVkLgoKVGhlIHJlZnVuZGFibGUgYW1vdW50IGlzIGB0b3RhbF9hbW91bnQgLSByZXZva2VkX3Zlc3RlZCAtCmFscmVhZHlfcmVmdW5kZWRgLCBjb21wdXRlZCB3aXRoIGNoZWNrZWQgYXJpdGhtZXRpYy4gVGhlIFNFUC00MQp0cmFuc2ZlciBydW5zIGJlZm9yZSB0aGUgcmVmdW5kZWQgdG90YWwgaXMgd3JpdHRlbiwgc28gYSBmYWlsZWQKdHJhbnNmZXIgcmVjb3JkcyBub3RoaW5nLiBXaGVuIG5vdGhpbmcgaXMgcmVmdW5kYWJsZSB0aGUgY2FsbCByZXR1cm5zCmAwYCB3aXRob3V0IGEgdHJhbnNmZXIsIGEgd3JpdGUsIG9yIGFuIGV2ZW50LCBzbyByZXBlYXRpbmcgaXQgY2FuIG5ldmVyCnBheSB0d2ljZS4KCiMgRXJyb3JzCgoqIFtgRm9yZ2VFcnJvcjo6Tm90Rm91bmRgXSDigJQgbm8gbGluZWFyIHNjaGVkdWxlIHdpdGggdGhpcyBpZC4KKiBbYEZvcmdlRXJyb3I6OkludmFsaWRJbnB1dGBdIOKAlCB0aGUgc2NoZWR1bGUgaXMgbm90IGBSZXZva2VkYC4KKiBbYEZvcmdlRXJyb3I6OkFyaXRobWV0aWNPdmVyZmxvd2BdIOKAlCB0aGUgcmVmdW5kYWJsZSBhbW91bnQgZG9lcyBub3QKZml0IHRoZSByZWNvcmRlZCB0b3RhbHMuCiogW2BGb3JnZUVycm9yOjpUb2tlblRyYW5zZmVyRmFpbGVkYF0g4oCUIHRoZSB0b2tlbiByZWplY3RlZCB0aGUgcmVmdW5kLgAAAAAADnJlZnVuZF9yZXZva2VkAAAAAAABAAAAAAAAAAtzY2hlZHVsZV9pZAAAAAAGAAAAAQAAA+kAAAALAAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAAxNSZXZva2UgYSBsaW5lYXIgc2NoZWR1bGUgYmVmb3JlIGNvbXBsZXRpb24gYW5kIHBlcm1hbmVudGx5IHN0b3AKZnVydGhlciB2ZXN0aW5nLgoKVHJhbnNpdGlvbnMgYExvY2tlZCB8IFZlc3RpbmcgLT4gUmV2b2tlZGAgYW5kIGZyZWV6ZXMgdGhlIHZlc3RlZAphbW91bnQgYXQgdGhpcyBsZWRnZXIgdGltZXN0YW1wIGludG8gYHJldm9rZWRfdmVzdGVkYDogYGNsYWltYAphZnRlcndhcmRzIHN1Y2NlZWRzIG9ubHkgdXAgdG8gdGhhdCBhbW91bnQsIGFuZCBgY2xhaW1hYmxlYCByZXR1cm5zCmAwYCBvbmNlIGl0IGlzIGNsYWltZWQuIFB1cmUgc3RhdGUtbWFjaGluZSBsb2dpYyDigJQgbm8gdG9rZW5zIG1vdmUgYXQKcmV2b2NhdGlvbi4gUmVxdWlyZXMgdGhlIGBmdW5kZXJgIHJlY29yZGVkIGF0IGNyZWF0aW9uOyB0aGUKYmVuZWZpY2lhcnkgY2Fubm90IHJldm9rZS4KCiMgRXJyb3JzCgoqIFtgRm9yZ2VFcnJvcjo6Tm90Rm91bmRgXSDigJQgbm8gbGluZWFyIHNjaGVkdWxlIHdpdGggdGhpcyBpZCAoYQp0cmFuY2hlIGlkIGlzIGBOb3RGb3VuZGAgaGVyZSkuCiogW2BGb3JnZUVycm9yOjpJbnZhbGlkSW5wdXRgXSDigJQgdGhlIHNjaGVkdWxlIGlzIGBDb21wbGV0ZWRgIG9yCmFscmVhZHkgYFJldm9rZWRgOyBkb3VibGUtcmV2b2tlIGlzIGltcG9zc2libGUuCiogW2BGb3JnZUVycm9yOjpVbmF1dGhvcml6ZWRgXSDigJQgdGhlIGZ1bmRlciBhdXRob3JpemF0aW9uIGlzIG1pc3NpbmcKb3IgaW52YWxpZCAoYSBub24tZnVuZGVyIGNhbGxlciBpcyByZWplY3RlZCBhdCB0aGUgaG9zdCkuAAAAAAZyZXZva2UAAAAAAAEAAAAAAAAAC3NjaGVkdWxlX2lkAAAAAAYAAAABAAAD6QAAAAIAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAz9SZXZva2UgYSB0cmFuY2hlIHNjaGVkdWxlIGJlZm9yZSBhbGwgdHJhbmNoZXMgaGF2ZSB1bmxvY2tlZCwgcmVmdW5kCnRoZSBsb2NrZWQgcmVtYWluZGVyIHRvIHRoZSBmdW5kZXIsIGFuZCBwZXJtYW5lbnRseSBzdG9wIGZ1cnRoZXIKdW5sb2Nrcy4KClRyYW5zaXRpb25zIGBMb2NrZWQgfCBWZXN0aW5nIC0+IFJldm9rZWRgLCBmcmVlemVzIHRoZSBjdW11bGF0aXZlCnVubG9ja2VkIGFtb3VudCBhdCB0aGUgcmV2b2NhdGlvbiBsZWRnZXIgdGltZXN0YW1wIGluCmByZXZva2VkX3VubG9ja2VkYCwgdHJhbnNmZXJzIGB0b3RhbF9hbW91bnQgLSByZXZva2VkX3VubG9ja2VkYCB0byB0aGUKZnVuZGVyIGJlZm9yZSB3cml0aW5nIHN0b3JhZ2UgKHRyYW5zZmVyLWJlZm9yZS1zdGF0ZSksIGFuZCByZWNvcmRzIHRoZQpyZWZ1bmRlZCBhbW91bnQgaW4gYHJlZnVuZGVkX2Ftb3VudGAuCgojIEVycm9ycwoKKiBbYEZvcmdlRXJyb3I6Ok5vdEZvdW5kYF0g4oCUIG5vIHRyYW5jaGUgc2NoZWR1bGUgd2l0aCB0aGlzIGlkLgoqIFtgRm9yZ2VFcnJvcjo6SW52YWxpZElucHV0YF0g4oCUIHRoZSBzY2hlZHVsZSBpcyBgQ29tcGxldGVkYCwgYWxyZWFkeQpgUmV2b2tlZGAsIG9yIGV2ZXJ5IHRyYW5jaGUgaGFzIGFscmVhZHkgdW5sb2NrZWQuCiogW2BGb3JnZUVycm9yOjpBcml0aG1ldGljT3ZlcmZsb3dgXSDigJQgY2hlY2tlZCBiYWxhbmNlIHN1YnRyYWN0aW9uCmZhaWxlZC4KKiBbYEZvcmdlRXJyb3I6OlRva2VuVHJhbnNmZXJGYWlsZWRgXSDigJQgdGhlIHRva2VuIGNvbnRyYWN0IHJlamVjdGVkCnRoZSByZWZ1bmQ7IHRoZSBzY2hlZHVsZSBpcyBsZWZ0IHVuY2hhbmdlZC4AAAAAF3Jldm9rZV90cmFuY2hlX3NjaGVkdWxlAAAAAAEAAAAAAAAAC3NjaGVkdWxlX2lkAAAAAAYAAAABAAAD6QAAAAsAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAEBMaXN0IHNjaGVkdWxlIElEcyBpbiBjcmVhdGlvbiBvcmRlciBmb3IgdGhlIGN1cnJlbnQgYmVuZWZpY2lhcnkuAAAAGXNjaGVkdWxlc19mb3JfYmVuZWZpY2lhcnkAAAAAAAADAAAAAAAAAAtiZW5lZmljaWFyeQAAAAATAAAAAAAAAAZvZmZzZXQAAAAAAAQAAAAAAAAABWxpbWl0AAAAAAAABAAAAAEAAAPpAAAD6gAAAAYAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAADxMaXN0IHNjaGVkdWxlIElEcyBpbiBjcmVhdGlvbiBvcmRlciBmb3IgdGhlIHJlY29yZGVkIGZ1bmRlci4AAAAUc2NoZWR1bGVzX2Zvcl9mdW5kZXIAAAADAAAAAAAAAAZmdW5kZXIAAAAAABMAAAAAAAAABm9mZnNldAAAAAAABAAAAAAAAAAFbGltaXQAAAAAAAAEAAAAAQAAA+kAAAPqAAAABgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAAAAAAAPc3RvcmFnZV92ZXJzaW9uAAAAAAAAAAABAAAABA==",
        "AAAAAAAAAOdFeHRlbmQgdGhlIHBlcnNpc3RlbnQgVFRMIG9mIGEgc2NoZWR1bGUgd2l0aG91dCBjaGFuZ2luZyBpdHMgYnVzaW5lc3MKc3RhdGUgKHBlcm1pc3Npb25sZXNzIGtlZXBlciBlbnRyeXBvaW50KS4gQ292ZXJzIGxpbmVhciBhbmQgdHJhbmNoZQpzY2hlZHVsZXMgb2YgZWl0aGVyIHN0b3JhZ2UgZ2VuZXJhdGlvbjsgYW4gdW5rbm93biBvciBleHBpcmVkIGlkIGlzCltgRm9yZ2VFcnJvcjo6Tm90Rm91bmRgXS4AAAAACXRvdWNoX3R0bAAAAAAAAAEAAAAAAAAAC3NjaGVkdWxlX2lkAAAAAAYAAAABAAAD6QAAAAIAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAAAAAAAHdXBncmFkZQAAAAADAAAAAAAAAAVhZG1pbgAAAAAAABMAAAAAAAAACXdhc21faGFzaAAAAAAAA+4AAAAgAAAAAAAAAA50YXJnZXRfdmVyc2lvbgAAAAAABAAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAABQAAAAAAAAAAAAAAGUJlbmVmaWNpYXJ5UmVhc3NpZ25lZEZyb20AAAAAAAABAAAAG2JlbmVmaWNpYXJ5X3JlYXNzaWduZWRfZnJvbQAAAAAFAAAAAAAAAAtzY2hlZHVsZV9pZAAAAAAGAAAAAQAAAAAAAAALYmVuZWZpY2lhcnkAAAAAEwAAAAEAAAAAAAAAD25ld19iZW5lZmljaWFyeQAAAAATAAAAAAAAAAAAAAAQdmVzdGVkX3VuY2xhaW1lZAAAAAsAAAAAAAAAAAAAABJyZWFzc2lnbm1lbnRfY291bnQAAAAAAAQAAAAAAAAAAg==",
        "AAAABQAAAAAAAAAAAAAAF0JlbmVmaWNpYXJ5UmVhc3NpZ25lZFRvAAAAAAEAAAAZYmVuZWZpY2lhcnlfcmVhc3NpZ25lZF90bwAAAAAAAAUAAAAAAAAAC3NjaGVkdWxlX2lkAAAAAAYAAAABAAAAAAAAAAtiZW5lZmljaWFyeQAAAAATAAAAAQAAAAAAAAAPb2xkX2JlbmVmaWNpYXJ5AAAAABMAAAAAAAAAAAAAABB2ZXN0ZWRfdW5jbGFpbWVkAAAACwAAAAAAAAAAAAAAEnJlYXNzaWdubWVudF9jb3VudAAAAAAABAAAAAAAAAAC",
        "AAAABQAAAAAAAAAAAAAAFVJlYXNzaWdubWVudENhbmNlbGxlZAAAAAAAAAEAAAAWcmVhc3NpZ25tZW50X2NhbmNlbGxlZAAAAAAAAwAAAAAAAAALc2NoZWR1bGVfaWQAAAAABgAAAAEAAAAAAAAABmZ1bmRlcgAAAAAAEwAAAAEAAAAAAAAAE3BlbmRpbmdfYmVuZWZpY2lhcnkAAAAAEwAAAAAAAAAC",
        "AAAABQAAAAAAAAAAAAAAFFJlYXNzaWdubWVudFByb3Bvc2VkAAAAAQAAABVyZWFzc2lnbm1lbnRfcHJvcG9zZWQAAAAAAAAEAAAAAAAAAAtzY2hlZHVsZV9pZAAAAAAGAAAAAQAAAAAAAAAGZnVuZGVyAAAAAAATAAAAAQAAAAAAAAATY3VycmVudF9iZW5lZmljaWFyeQAAAAATAAAAAAAAAAAAAAATcGVuZGluZ19iZW5lZmljaWFyeQAAAAATAAAAAAAAAAI=",
        "AAAABQAAAEhUaGUgdW52ZXN0ZWQgcmVtYWluZGVyIG9mIGEgcmV2b2tlZCBzY2hlZHVsZSB3YXMgcmV0dXJuZWQgdG8gaXRzCmZ1bmRlci4AAAAAAAAAD1Jldm9rZWRSZWZ1bmRlZAAAAAABAAAAEHJldm9rZWRfcmVmdW5kZWQAAAADAAAAAAAAAAtzY2hlZHVsZV9pZAAAAAAGAAAAAQAAAAAAAAAGZnVuZGVyAAAAAAATAAAAAQAAAAAAAAAGYW1vdW50AAAAAAALAAAAAAAAAAI=",
        "AAAABQAAAAAAAAAAAAAAD1NjaGVkdWxlQ3JlYXRlZAAAAAABAAAAEHNjaGVkdWxlX2NyZWF0ZWQAAAAFAAAAAAAAAAtzY2hlZHVsZV9pZAAAAAAGAAAAAQAAAAAAAAALYmVuZWZpY2lhcnkAAAAAEwAAAAAAAAAAAAAADHRvdGFsX2Ftb3VudAAAAAsAAAAAAAAAAAAAAAVjbGlmZgAAAAAAAAYAAAAAAAAAAAAAAAhkdXJhdGlvbgAAAAYAAAAAAAAAAg==",
        "AAAABQAAAG1PbmUgY2xpZmZlZCB0cmFuY2hlIChvciBvbmUgdHJhbmNoZSdzIHNoYXJlIG9mIGFuIGFnZ3JlZ2F0ZSBjbGFpbSkKcGFpZCBhIG5vbi16ZXJvIGFtb3VudCB0byB0aGUgYmVuZWZpY2lhcnkuAAAAAAAAAAAAAA5UcmFuY2hlQ2xhaW1lZAAAAAAAAQAAAA90cmFuY2hlX2NsYWltZWQAAAAABAAAAAAAAAALc2NoZWR1bGVfaWQAAAAABgAAAAEAAAAAAAAADXRyYW5jaGVfaW5kZXgAAAAAAAAEAAAAAQAAAAAAAAALYmVuZWZpY2lhcnkAAAAAEwAAAAAAAAAAAAAABmFtb3VudAAAAAAACwAAAAAAAAAC",
        "AAAABQAAAJdBIHRyYW5jaGUgc2NoZWR1bGUgd2FzIHJldm9rZWQ6IHRoZSBsb2NrZWQgcmVtYWluZGVyIHdhcyByZWZ1bmRlZCB0bwp0aGUgZnVuZGVyLCBhbmQgYW55IHRyYW5jaGVzIGFscmVhZHkgdW5sb2NrZWQgcmVtYWluIGNsYWltYWJsZSBieSB0aGUKYmVuZWZpY2lhcnkuAAAAAAAAAAAOVHJhbmNoZVJldm9rZWQAAAAAAAEAAAAPdHJhbmNoZV9yZXZva2VkAAAAAAQAAAAAAAAAC3NjaGVkdWxlX2lkAAAAAAYAAAABAAAAAAAAAAZmdW5kZXIAAAAAABMAAAABAAAAN0N1bXVsYXRpdmUgYW1vdW50IHVubG9ja2VkIGF0IHRoZSByZXZvY2F0aW9uIHRpbWVzdGFtcC4AAAAAFnVubG9ja2VkX2F0X3Jldm9jYXRpb24AAAAAAAsAAAAAAAAAKExvY2tlZCByZW1haW5kZXIgcmVmdW5kZWQgdG8gdGhlIGZ1bmRlci4AAAAScmVmdW5kZWRfdG9fZnVuZGVyAAAAAAALAAAAAAAAAAI=",
        "AAAABQAAAC9BIGNsaWZmZWQtdHJhbmNoZSB2ZXN0aW5nIHNjaGVkdWxlIHdhcyBjcmVhdGVkLgAAAAAAAAAAFVRyYW5jaGVWZXN0aW5nQ3JlYXRlZAAAAAAAAAEAAAAXdHJhbmNoZV92ZXN0aW5nX2NyZWF0ZWQAAAAABAAAAAAAAAALc2NoZWR1bGVfaWQAAAAABgAAAAEAAAAAAAAAC2JlbmVmaWNpYXJ5AAAAABMAAAABAAAAAAAAAAx0b3RhbF9hbW91bnQAAAALAAAAAAAAAAAAAAANdHJhbmNoZV9jb3VudAAAAAAAAAQAAAAAAAAAAg==",
        "AAAABAAAAZxTaGFyZWQgZXJyb3IgdHlwZSB1c2VkIGFjcm9zcyBhbGwgU29yb2JhbiBGb3JnZSBjb250cmFjdHMuCgpEZWZpbmluZyBhIHNpbmdsZSBlcnJvciBlbnVtIGluIGBzaGFyZWQtdXRpbHNgIGtlZXBzIHRoZSBvbi1jaGFpbiBlcnJvcgpzcGFjZSBjb25zaXN0ZW50IGFuZCBpbnRlbGxpZ2libGUgdG8gU0RLIGNvbnN1bWVycywgYW5kIGF2b2lkcyBldmVyeQpjb250cmFjdCByZS1kZWNsYXJpbmcgdGhlIHNhbWUgZmFpbHVyZSBtb2Rlcy4gQ29udHJhY3QgY3JhdGVzIG1heSBleHBvc2UKdGhlaXIgb3duIGRvbWFpbi1zcGVjaWZpYyBlcnJvcnMsIGJ1dCBzaG91bGQgcHJlZmVyIHRoZXNlIHdoZXJlIHRoZXkgZml0LgoKRXJyb3IgY29kZXMgc3RhcnQgYXQgMTsgY29kZSAwIGlzIHJlc2VydmVkIGJ5IHRoZSBTb3JvYmFuIGhvc3QuAAAAAAAAAApGb3JnZUVycm9yAAAAAAAWAAAAM1RoZSBjYWxsZXIgaXMgbm90IHBlcm1pdHRlZCB0byBwZXJmb3JtIHRoaXMgYWN0aW9uLgAAAAAMVW5hdXRob3JpemVkAAAAAQAAAEpUaGUgcmVxdWVzdGVkIGVudGl0eSAoZXNjcm93LCBwcm9wb3NhbCwgc3Vic2NyaXB0aW9uLCAuLi4pIGRvZXMgbm90IGV4aXN0LgAAAAAACE5vdEZvdW5kAAAAAgAAAEhPbmUgb3IgbW9yZSBhcmd1bWVudHMgZmFpbGVkIHZhbGlkYXRpb24gKGUuZy4gemVybyBhbW91bnQsIGJhZCBhZGRyZXNzKS4AAAAMSW52YWxpZElucHV0AAAAAwAAAENUaGUgY29udHJhY3QgZG9lcyBub3QgaG9sZCBlbm91Z2ggYmFsYW5jZSB0byBzYXRpc2Z5IHRoZSBvcGVyYXRpb24uAAAAABFJbnN1ZmZpY2llbnRGdW5kcwAAAAAAAAQAAABCVGhlIGVudGl0eSB3YXMgYWxyZWFkeSBpbml0aWFsaXNlZDsgcmUtaW5pdGlhbGlzYXRpb24gaXMgcmVqZWN0ZWQuAAAAAAASQWxyZWFkeUluaXRpYWxpemVkAAAAAAAFAAAANlRoZSBlbnRpdHkgd2FzIGV4cGVjdGVkIHRvIGJlIGluaXRpYWxpc2VkIGJ1dCB3YXMgbm90LgAAAAAADk5vdEluaXRpYWxpemVkAAAAAAAGAAAANkFuIG9wZXJhdGlvbiB3YXMgYXR0ZW1wdGVkIGFmdGVyIGl0cyBkZWFkbGluZSBlbGFwc2VkLgAAAAAAD0RlYWRsaW5lUmVhY2hlZAAAAAAHAAAAQUEgcmVxdWlyZWQgdG9rZW4gYWxsb3dhbmNlIHdhcyBsb3dlciB0aGFuIHRoZSBhbW91bnQgYmVpbmcgc3BlbnQuAAAAAAAAFUluc3VmZmljaWVudEFsbG93YW5jZQAAAAAAAAgAAAAjQW4gYXJpdGhtZXRpYyBvcGVyYXRpb24gb3ZlcmZsb3dlZC4AAAAAEkFyaXRobWV0aWNPdmVyZmxvdwAAAAAACQAAAEJDb250cmFjdC1zcGVjaWZpYyBlcnJvciB0aGF0IGRvZXMgbm90IG1hcCB0byB0aGUgY2F0ZWdvcmllcyBhYm92ZS4AAAAAAAZDdXN0b20AAAAAAAoAAAFsQSBTRVAtNDEgdG9rZW4gaW52b2NhdGlvbiBmYWlsZWQgKGluc3VmZmljaWVudCBiYWxhbmNlLCBtaXNzaW5nIG9yCmRlYXV0aG9yaXplZCB0cnVzdGxpbmUsIHVuZGVwbG95ZWQgdG9rZW4gY29udHJhY3QsIG9yIHRva2VuLWxvZ2ljCnJlamVjdGlvbikuIFRoZSByYXcgdG9rZW4gZXJyb3IgZGlzY3JpbWluYW50IGlzIGludGVudGlvbmFsbHkgbm90CmZvcndhcmRlZCDigJQgY2FsbGVycyBjYW5ub3QgdGVsbCB3aGljaCBjb250cmFjdCBwcm9kdWNlZCBhIGZvcndhcmRlZApjb2RlLCBzbyBpdCBpcyBidWNrZXRlZDsgdGhlIHJvb3QgY2F1c2UgcmVtYWlucyB2aXNpYmxlIGluIHRoZQp0cmFuc2FjdGlvbidzIGRpYWdub3N0aWMgZXZlbnRzLgAAABNUb2tlblRyYW5zZmVyRmFpbGVkAAAAAAsAAADbQSBjcm9zcy1jb250cmFjdCBpbnZvY2F0aW9uIGZhaWxlZCAodGFyZ2V0IHJldmVydGVkIG9yIGhvc3QKYWJvcnQpLiBUaGUgdGFyZ2V0IHJldmVydHMgYXJlIHN1cmZhY2VkIGhlcmUgc28gdGhlIGNhbGxlciBjYW4KZGlzdGluZ3Vpc2ggdGhlbSBmcm9tIHRva2VuLXRyYW5zZmVyIGZhaWx1cmVzLCBhbmQgdGhlIGludm9raW5nCnRyYW5zYWN0aW9uIGlzIGxlZnQgdW4tZXhlY3V0ZWQuAAAAABhDb250cmFjdEludm9jYXRpb25GYWlsZWQAAAAMAAABDFRoZSByZXF1ZXN0ZWQgd2l0aGRyYXdhbCB3b3VsZCBwdXNoIGEgdG9rZW4ncyByb2xsaW5nLXdpbmRvdyB0b3RhbApwYXN0IGl0cyBjb25maWd1cmVkIHdpdGhkcmF3YWwgbGltaXQuIEtlcHQgZGlzdGluY3QgZnJvbQpbYEZvcmdlRXJyb3I6OkludmFsaWRJbnB1dGBdIHNvIGEgY2FsbGVyIGNhbiB0ZWxsIGEgcG9saWN5IHJlamVjdGlvbgooYSB2YWxpZCB3aXRoZHJhd2FsIHRoYXQgaXMgdG9vIGxhcmdlIHJpZ2h0IG5vdykgZnJvbSBhIG1hbGZvcm1lZAphcmd1bWVudC4AAAAXV2l0aGRyYXdhbExpbWl0RXhjZWVkZWQAAAAADQAAARtBIHN1YnNjcmlwdGlvbiBpcyBpbiB0aGUgYFBhc3REdWVgIGxhcHNlZCBzdGF0ZSBhbmQgdGhlIHJlcXVlc3RlZApvcGVyYXRpb24gY2Fubm90IGJlIHBlcmZvcm1lZCB1bnRpbCBhIGNhdGNoLXVwIGNoYXJnZSByZXN0b3JlcyBpdCB0bwpgQWN0aXZlYC4gS2VwdCBkaXN0aW5jdCBmcm9tIFtgRm9yZ2VFcnJvcjo6RGVhZGxpbmVSZWFjaGVkYF0gc28gYSBjYWxsZXIKY2FuIHRlbGwgYSBsYXBzZWQgYmlsbGluZyBzdGF0ZSBmcm9tIGFuIGFyZ3VtZW50IHRoYXQgd2FzIG1lcmVseQp0b28gZWFybHkuAAAAABNTdWJzY3JpcHRpb25QYXN0RHVlAAAAAA4AAABxQSBwcm9wb3NlciBoYXMgcmVhY2hlZCB0aGUgbWF4aW11bSBhbGxvd2VkIGNvbmN1cnJlbnQgYWN0aXZlIHByb3Bvc2FscwpvciBpcyB3aXRoaW4gdGhlIHByb3Bvc2VyIGNvb2xkb3duIHdpbmRvdy4AAAAAAAAQUHJvcG9zZXJDb29sZG93bgAAAA8AAAEvQSBzZWxsZXIncyByZWxlYXNlIHJlcXVlc3QgaXMgd2FpdGluZyBvdXQgaXRzIHJldmlldyB3aW5kb3csIHNvIHRoZQpidXllciBjYW5ub3QgdGFrZSB0aGUgZnVuZHMgYmFjayBieSByZWZ1bmRpbmcuIFRoZSBidXllciBjYW4gYXBwcm92ZQp0aGUgcmVsZWFzZSBvciByYWlzZSBhIGRpc3B1dGUgaW5zdGVhZC4gS2VwdCBkaXN0aW5jdCBmcm9tCltgRm9yZ2VFcnJvcjo6SW52YWxpZElucHV0YF0gc28gYSB3YWxsZXQgY2FuIGV4cGxhaW4gd2h5IHRoZSByZWZ1bmQKd2FzIHJlZnVzZWQgYW5kIG9mZmVyIHRoZSBkaXNwdXRlIHBhdGguAAAAAA5SZWxlYXNlUGVuZGluZwAAAAAAEAAAADlUaGUgY3VycmVudCBsaWZlY3ljbGUgc3RhdGUgZG9lcyBub3QgYWxsb3cgdGhlIG9wZXJhdGlvbi4AAAAAAAAMSW52YWxpZFN0YXRlAAAAEQAAAK5BIHRyYW5jaGUgaW5kZXggcGFzc2VkIHRvIGEgcGVyLXRyYW5jaGUgdmVzdGluZyBvcGVyYXRpb24gaXMgb3V0c2lkZQp0aGUgc2NoZWR1bGUncyB0cmFuY2hlIHRhYmxlOyBpbnNwZWN0IHRoZSByZWNvcmRlZCB0cmFuY2hlIGNvdW50IGFuZApyZXRyeSB3aXRoIGEgdmFsaWQgemVyby1iYXNlZCBpbmRleC4AAAAAABZUcmFuY2hlSW5kZXhPdXRPZlJhbmdlAAAAAAASAAAAvlRoZSBzZWxlY3RlZCBhcmJpdGVyIGlzIG5vdCBpbiB0aGUgZXh0ZXJuYWwgYXJiaXRlciByZWdpc3RyeSAobmV2ZXIKcmVnaXN0ZXJlZCwgb3Igc2luY2UgcmVtb3ZlZCkuIEtlcHQgZGlzdGluY3QgZnJvbQpbYEZvcmdlRXJyb3I6Ok5vdEZvdW5kYF0gc28gYSB3YWxsZXQgY2FuIHByb21wdCBmb3IgYSBkaWZmZXJlbnQgYXJiaXRlci4AAAAAABRBcmJpdGVyTm90UmVnaXN0ZXJlZAAAABMAAABAVGhlIGFyYml0ZXIgaXMgYWxyZWFkeSBwcmVzZW50IGluIHRoZSBleHRlcm5hbCBhcmJpdGVyIHJlZ2lzdHJ5LgAAABhBcmJpdGVyQWxyZWFkeVJlZ2lzdGVyZWQAAAAUAAAATEEgcHJvcG9zZXIgZG9lcyBub3QgaGF2ZSBlbm91Z2ggZWZmZWN0aXZlIHZvdGluZyBwb3dlciB0byBjcmVhdGUgYSBwcm9wb3NhbC4AAAAZSW5zdWZmaWNpZW50UHJvcG9zZXJQb3dlcgAAAAAAABUAAABJQSBzdWNjZWVkZWQgcHJvcG9zYWwgd2FzIG5vdCBleGVjdXRlZCB3aXRoaW4gaXRzIGNvbmZpZ3VyZWQgZ3JhY2UgcGVyaW9kLgAAAAAAAA9Qcm9wb3NhbEV4cGlyZWQAAAAAFg==" ]),
      options
    )
  }
  public readonly fromJSON = {
    claim: this.txFromJSON<Result<i128>>,
        revoke: this.txFromJSON<Result<void>>,
        migrate: this.txFromJSON<Result<void>>,
        upgrade: this.txFromJSON<Result<void>>,
        claim_for: this.txFromJSON<Result<i128>>,
        claimable: this.txFromJSON<Result<i128>>,
        touch_ttl: this.txFromJSON<Result<void>>,
        get_status: this.txFromJSON<Result<VestingStatus>>,
        get_schedule: this.txFromJSON<Result<VestingSchedule>>,
        claim_tranche: this.txFromJSON<Result<i128>>,
        claimable_for: this.txFromJSON<Result<i128>>,
        cancel_upgrade: this.txFromJSON<Result<void>>,
        refund_revoked: this.txFromJSON<Result<i128>>,
        create_schedule: this.txFromJSON<Result<u64>>,
        pending_upgrade: this.txFromJSON<Option<u32>>,
        preview_tranche: this.txFromJSON<Result<TranchePreview>>,
        storage_version: this.txFromJSON<u32>,
        claimable_tranche: this.txFromJSON<Result<i128>>,
        preview_claimable: this.txFromJSON<Result<TranchePreview>>,
        accept_reassignment: this.txFromJSON<Result<void>>,
        cancel_reassignment: this.txFromJSON<Result<void>>,
        get_schedule_status: this.txFromJSON<Result<ScheduleStatus>>,
        pending_beneficiary: this.txFromJSON<Result<Option<string>>>,
        get_tranche_schedule: this.txFromJSON<Result<TrancheSchedule>>,
        propose_reassignment: this.txFromJSON<Result<void>>,
        reassign_beneficiary: this.txFromJSON<Result<void>>,
        schedules_for_funder: this.txFromJSON<Result<Array<u64>>>,
        create_schedules_batch: this.txFromJSON<Result<Array<u64>>>,
        create_tranche_schedule: this.txFromJSON<Result<u64>>,
        revoke_tranche_schedule: this.txFromJSON<Result<i128>>,
        schedules_for_beneficiary: this.txFromJSON<Result<Array<u64>>>,
        get_tranche_vesting_schedule: this.txFromJSON<Result<TrancheVestingSchedule>>,
        create_tranche_vesting_schedule: this.txFromJSON<Result<u64>>
  }
}