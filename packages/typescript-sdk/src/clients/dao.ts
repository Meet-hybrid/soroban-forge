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
 * A single governance proposal.
 */
export interface Proposal {
  /**
 * Encoded action to execute on success.
 */
action: Buffer;
  /**
 * Tally of "against" votes (in governance-token units).
 */
against_votes: i128;
  /**
 * Bond amount posted at creation; the exact figure refunded or
 * forfeited on the terminal transition.
 */
bond_amount: i128;
  /**
 * Lifecycle of this proposal's bond. Moves in the same frame as the
 * terminal proposal state, exactly once.
 */
bond_state: BondState;
  /**
 * SEP-41 token this proposal's bond was posted in (the configured
 * token at creation time).
 */
bond_token: string;
  /**
 * Proposal whose execution blocks this one.
 */
conflicts_with: Option<u64>;
  /**
 * Tally of "for" votes (in governance-token units).
 */
for_votes: i128;
  /**
 * Stable identifier assigned at creation.
 */
proposal_id: u64;
  /**
 * Address that created the proposal.
 */
proposer: string;
  /**
 * Proposals that must execute before this one.
 */
requires: Array<u64>;
  /**
 * Current state.
 */
state: ProposalState;
  /**
 * Target contract to invoke on successful execution.
 */
target: string;
  /**
 * Ledger timestamp at which voting closes.
 */
voting_ends: u64;
}

/**
 * Lifecycle state of the bond posted for a proposal.
 */
export type BondState = {tag: "Posted", values: void} | {tag: "Refunded", values: void} | {tag: "Forfeited", values: void};


/**
 * The one-time proposal-bond configuration.
 *
 * Written once by [`DaoGovernance::configure_bond`] and immutable
 * afterwards; read by `propose` (what to pull) and by the terminal
 * transitions (where a forfeit goes).
 */
export interface BondConfig {
  /**
 * Amount of `token` pulled from the proposer on `propose`.
 */
amount: i128;
  /**
 * SEP-41 token every proposal must post as a bond.
 */
token: string;
  /**
 * Receives bonds forfeited by defeated proposals. Never receives
 * refunds and holds no other authority.
 */
treasury: string;
}


/**
 * Immutable receipt for a single proposal vote.
 *
 * `support` and `weight` are the values recorded at vote time. They are never
 * recalculated from the voter's current token balance.
 */
export interface VoteReceipt {
  /**
 * Whether this voter cast a vote on the proposal.
 */
has_voted: boolean;
  /**
 * Recorded direction: `Some(true)` for, `Some(false)` against.
 * `None` means no vote was recorded. Abstain is not supported by `vote`.
 */
support: Option<boolean>;
  /**
 * Governance-token balance recorded when the vote was cast.
 */
weight: i128;
}


/**
 * Read-only vote-power snapshot for a voter on a proposal.
 *
 * Exposes the snapshot ledger and timestamp alongside the immutable weight
 * recorded when the vote was cast (or `0` when the address has not voted).
 */
export interface VoteSnapshot {
  /**
 * Whether this voter cast a vote on the proposal.
 */
has_voted: boolean;
  /**
 * Proposal identifier.
 */
proposal_id: u64;
  /**
 * Ledger sequence when the snapshot was recorded.
 */
snapshot_ledger: u32;
  /**
 * Ledger timestamp when the snapshot was recorded.
 */
snapshot_timestamp: u64;
  /**
 * Recorded vote direction (`Some(true)` for, `Some(false)` against, `None` if not voted).
 */
support: Option<boolean>;
  /**
 * Recorded voting weight (`0` for non-voters).
 */
weight: i128;
}

/**
 * Lifecycle state of a governance proposal.
 */
export type ProposalState = {tag: "Active", values: void} | {tag: "Succeeded", values: void} | {tag: "Defeated", values: void} | {tag: "Executed", values: void} | {tag: "Queued", values: void} | {tag: "Cancelled", values: void} | {tag: "Vetoed", values: void} | {tag: "Expired", values: void};


/**
 * Dependency edges exposed to indexers independently of the full proposal.
 */
export interface DependencyView {
  /**
 * Proposal whose execution blocks this proposal.
 */
conflicts_with: Option<u64>;
  /**
 * Proposals that must execute first.
 */
requires: Array<u64>;
}


/**
 * A read-only summary of a proposal's readiness state.
 *
 * Returned by [`SorobanForgeDaoGovernance::get_proposal_status`].
 * Distinguishes executable, retryable, expired, rejected, and terminal
 * states where applicable.
 */
export interface ProposalStatus {
  /**
 * Tally of "against" votes in governance-token units.
 */
against_votes: i128;
  /**
 * Tally of "for" votes in governance-token units.
 */
for_votes: i128;
  /**
 * Whether the proposal can be executed now (i.e. `Succeeded` with
 * dependencies met and voting deadline passed).
 */
is_executable: boolean;
  /**
 * Whether the proposal is in a retryable state (e.g. `Succeeded` whose
 * target invocation previously failed; bond still in custody).
 */
is_retryable: boolean;
  /**
 * Unique proposal identifier.
 */
proposal_id: u64;
  /**
 * Current lifecycle state of the proposal.
 */
state: ProposalState;
  /**
 * Ledger timestamp at which voting closes (0 if proposal is not `Active`).
 */
voting_ends: u64;
}


/**
 * A bounded page of proposal IDs created by one proposer.
 */
export interface ProposalIdsPage {
  /**
 * Offset to pass as the next cursor, or `None` when the page is final.
 */
next_cursor: Option<u64>;
  /**
 * Proposal IDs in creation order.
 */
proposal_ids: Array<u64>;
}


/**
 * Authenticated governance policy controlling proposal lifecycle rules.
 */
export interface GovernancePolicy {
  /**
 * Minimum total votes cast (for + against) required for finalization.
 */
min_participation: i128;
  /**
 * Quorum required for proposal approval in basis points (0..=10_000).
 */
quorum_bps: u32;
  /**
 * Default or enforced voting window length in seconds.
 */
voting_period: u64;
}


/**
 * Snapshot ledger sequence and timestamp recorded for a proposal.
 */
export interface ProposalSnapshot {
  /**
 * Proposal identifier.
 */
proposal_id: u64;
  /**
 * Ledger sequence number at which the proposal was created.
 */
snapshot_ledger: u32;
  /**
 * Ledger timestamp at which the proposal was created.
 */
snapshot_timestamp: u64;
}


/**
 * A page of proposals on which a voter has cast a vote.
 */
export interface VoterProposalsPage {
  /**
 * Proposal ids in first-vote order (oldest first).
 */
ids: Array<u64>;
  /**
 * Offset for the next page, or `None` at the end of the history.
 */
next_cursor: Option<u32>;
  /**
 * Total indexed proposals for this voter.
 */
total: u32;
}

/**
 * Typed per-item result returned by [`DaoGovernance::get_proposals_batch`].
 */
export type ProposalLookupResult = {tag: "Found", values: readonly [Proposal]} | {tag: "Missing", values: readonly [u64]};


/**
 * Read-only snapshot of DAO voting token, governance authority, policy, and bond config.
 */
export interface GovernanceConfigSummary {
  /**
 * Configured bond amount (0 when unconfigured).
 */
bond_amount: i128;
  /**
 * Whether proposal bond configuration has been set.
 */
bond_configured: boolean;
  /**
 * Configured bond token address, if configured.
 */
bond_token: Option<string>;
  /**
 * Configured bond treasury address, if configured.
 */
bond_treasury: Option<string>;
  /**
 * Configured governance address, if set.
 */
governance: Option<string>;
  /**
 * Configured governance token address, if initialized.
 */
governance_token: Option<string>;
  /**
 * Active governance policy (defaults to zeroed fields when unset).
 */
policy: GovernancePolicy;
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
   * Construct and simulate a vote transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Cast a vote on an active proposal.
   *
   * Requires the voter. Each voter may vote exactly once; voting is closed
   * once the deadline (`voting_ends`) passes.
   */
  vote: ({proposal_id, voter, support}: {proposal_id: u64, voter: string, support: boolean}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a execute transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Finalise a proposal once voting has ended, and execute passed proposals.
   *
   * Callable by anyone after the deadline (permissionless execution), and
   * — on the paths that release a bond — permissionless in the token
   * sense too: contract self-authorization covers the outgoing transfer.
   *
   * - An `Active` proposal past deadline transitions to `Succeeded` on a
   * strict majority of `for` votes (the bond stays in custody until a
   * terminal transition), freeing the proposer's open-proposal slot; or
   * to `Defeated` otherwise — forfeiting the bond to the treasury
   * **before** the state write and freeing the slot.
   * - A `Succeeded` proposal performs a real cross-contract call to `target`
   * with `action` (`target.execute(action)`). On successful invocation,
   * it refunds the bond to the proposer, then transitions to the
   * terminal `Executed` state and emits an `Executed` event.
   * - If the target invocation reverts, `ForgeError::ContractInvocationFailed`
   * is returned and the proposal remains `Succeeded` (not `Executed`),
   * leaving target state unc
   */
  execute: ({proposal_id}: {proposal_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a migrate transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  migrate: ({admin}: {admin: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a propose transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Create a new proposal and return its stable id.
   *
   * Requires `duration > 0` and a configured bond. The proposer is
   * authorized at creation time, and their authorization covers the
   * nested bond pull.
   *
   * Ordering (load-bearing): the bond transfer runs **before** the id
   * counter, the proposal record, and the custody total are written, so a
   * failed transfer leaves no proposal record — see the module docs.
   */
  propose: ({proposer, target, action, duration, requires, conflicts_with}: {proposer: string, target: string, action: Buffer, duration: u64, requires: Array<u64>, conflicts_with: Option<u64>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<u64>>>

  /**
   * Construct and simulate a upgrade transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  upgrade: ({admin, wasm_hash, target_version}: {admin: string, wasm_hash: Buffer, target_version: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a delegate transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Delegate `from`'s voting weight to `to`.
   *
   * Requires `from.require_auth()`. Self-delegation and cycles are rejected.
   * Chains longer than [`MAX_DELEGATION_DEPTH`] hops are also rejected.
   */
  delegate: ({from, to}: {from: string, to: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a has_voted transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Check whether `voter` has voted on `proposal_id` (read-only view).
   *
   * Returns [`ForgeError::NotFound`] if `proposal_id` does not exist.
   */
  has_voted: ({proposal_id, voter}: {proposal_id: u64, voter: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<boolean>>>

  /**
   * Construct and simulate a touch_ttl transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Permissionless keeper: bump the proposal entry's TTL without changing
   * any state. The existence check is deliberate — touching a missing
   * id must fail loudly with `ForgeError::NotFound`.
   */
  touch_ttl: ({proposal_id}: {proposal_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a initialize transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Configure the governance token exactly once.
   */
  initialize: ({governance_token}: {governance_token: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a undelegate transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Remove `from`'s active delegation, restoring direct voting.
   */
  undelegate: ({from}: {from: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_deposit transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Governance tokens `account` currently has locked (read-only).
   */
  get_deposit: ({account}: {account: string}, options?: MethodOptions) => Promise<AssembledTransaction<i128>>

  /**
   * Construct and simulate a revise_vote transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Revise an already-cast vote to the opposite direction before the
   * voting deadline.
   *
   * The original weight (locked in the `VoteReceipt` at first-vote time)
   * is moved from the old tally side to the new side using checked
   * arithmetic. The token balance is **never re-read**: token transfers
   * after the initial `vote` call do not affect voting power.
   *
   * All state changes are atomic. A failing checked-arithmetic operation
   * returns an error before any storage write, so a failed revision leaves
   * tally and receipt unchanged.
   *
   * # Errors
   *
   * * [`ForgeError::InvalidState`] — proposal is not `Active` (expired,
   * cancelled, executed, or defeated).
   * * [`ForgeError::DeadlineReached`] — voting deadline has passed.
   * * [`ForgeError::InvalidInput`] — voter has not cast a vote, or `support`
   * is the same as the existing direction (unchanged vote).
   */
  revise_vote: ({proposal_id, voter, support}: {proposal_id: u64, voter: string, support: boolean}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a abstain_vote transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  abstain_vote: ({proposal_id, voter}: {proposal_id: u64, voter: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_delegate transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Return the address `account` has delegated to, or `None` (read-only).
   */
  get_delegate: ({account}: {account: string}, options?: MethodOptions) => Promise<AssembledTransaction<Option<string>>>

  /**
   * Construct and simulate a get_guardian transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Return the currently configured guardian address, if any.
   */
  get_guardian: (options?: MethodOptions) => Promise<AssembledTransaction<Option<string>>>

  /**
   * Construct and simulate a get_proposal transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read a stored proposal by id (read-only view).
   */
  get_proposal: ({proposal_id}: {proposal_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<Proposal>>>

  /**
   * Construct and simulate a set_guardian transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Set or clear the optional guardian address. Requires governance authorization.
   */
  set_guardian: ({guardian}: {guardian: Option<string>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a vote_abstain transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Cast an abstain vote. Abstains count toward participation and retain
   * the recorded voting weight, but do not change either outcome tally.
   */
  vote_abstain: ({proposal_id, voter}: {proposal_id: u64, voter: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a deposit_votes transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Lock `amount` governance tokens from `account` as voting weight.
   */
  deposit_votes: ({account, amount}: {account: string, amount: i128}, options?: MethodOptions) => Promise<AssembledTransaction<Result<i128>>>

  /**
   * Construct and simulate a get_proposals transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read a paginated slice of proposals ordered by proposal ID (read-only view).
   *
   * Bounds clamping:
   * - `limit == 0` returns `ForgeError::InvalidInput`.
   * - If `offset >= total`, returns an empty `Vec`.
   * - Returns at most `limit` items without overflowing.
   */
  get_proposals: ({offset, limit}: {offset: u32, limit: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Result<Array<Proposal>>>>

  /**
   * Construct and simulate a veto_proposal transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Veto a succeeded, unexecuted proposal. Requires guardian authorization and
   * forfeits any posted bond to the configured treasury.
   */
  veto_proposal: ({proposal_id}: {proposal_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a cancel_upgrade transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  cancel_upgrade: ({admin}: {admin: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a configure_bond transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Configure the proposal bond for the first and only time.
   *
   * Permissionless one-shot (see [`SorobanForgeDaoGovernance::configure_bond`]):
   * the deployer calls it in the deploy transaction and the configuration
   * never changes afterwards, so no privileged role exists.
   */
  configure_bond: ({token, amount, treasury}: {token: string, amount: i128, treasury: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a withdraw_votes transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Return `amount` locked governance tokens to `account`.
   */
  withdraw_votes: ({account, amount}: {account: string, amount: i128}, options?: MethodOptions) => Promise<AssembledTransaction<Result<i128>>>

  /**
   * Construct and simulate a cancel_proposal transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Withdraw an active proposal before it is executed.
   *
   * Requires the original proposer. A proposal may be cancelled even after
   * voting ends and quorum is met, as long as it has not been executed (or
   * already cancelled). A cancelled proposal is terminal: further votes and
   * execution are rejected, and its open-proposal slot is freed.
   *
   * The bond is refunded to the proposer in this same call: transfer
   * first, then the `Cancelled` state write — a failed refund surfaces
   * `TokenTransferFailed` with the proposal still `Active`.
   *
   * * [`ForgeError::NotFound`] — no proposal with this id.
   * * [`ForgeError::Unauthorized`] — `proposer` is not the original proposer.
   * * [`ForgeError::InvalidInput`] — the proposal is no longer `Active`.
   * * [`ForgeError::TokenTransferFailed`] — the bond refund failed.
   */
  cancel_proposal: ({proposal_id, proposer}: {proposal_id: u64, proposer: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a expire_proposal transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Settle a succeeded proposal whose execution grace period has passed.
   */
  expire_proposal: ({proposal_id}: {proposal_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_bond_config transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the bond configuration (read-only view).
   *
   * Returns `ForgeError::NotInitialized` while the contract has no bond
   * configuration — the same precondition `propose` enforces.
   */
  get_bond_config: (options?: MethodOptions) => Promise<AssembledTransaction<Result<BondConfig>>>

  /**
   * Construct and simulate a get_vote_reason transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  get_vote_reason: ({proposal_id, voter}: {proposal_id: u64, voter: string}, options?: MethodOptions) => Promise<AssembledTransaction<Option<Buffer>>>

  /**
   * Construct and simulate a pending_upgrade transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  pending_upgrade: (options?: MethodOptions) => Promise<AssembledTransaction<Option<u32>>>

  /**
   * Construct and simulate a set_vote_reason transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  set_vote_reason: ({proposal_id, voter, reason_hash}: {proposal_id: u64, voter: string, reason_hash: Buffer}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a storage_version transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  storage_version: (options?: MethodOptions) => Promise<AssembledTransaction<u32>>

  /**
   * Construct and simulate a get_dependencies transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Return a proposal's dependency edges for indexers.
   */
  get_dependencies: ({proposal_id}: {proposal_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<DependencyView>>>

  /**
   * Construct and simulate a get_vote_receipt transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the immutable vote receipt recorded for `voter` on `proposal_id`.
   *
   * This is a read-only view: it never writes storage, extends TTLs, or
   * recalculates voting power. A voter that has not voted receives
   * `has_voted: false`, `support: None`, and `weight: 0`. A malformed
   * `voter` address is rejected by the Soroban host before this query runs
   * (the shared error registry documents bad addresses as `InvalidInput`).
   *
   * # Errors
   *
   * * [`ForgeError::NotFound`] — no proposal with this id.
   */
  get_vote_receipt: ({proposal_id, voter}: {proposal_id: u64, voter: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<VoteReceipt>>>

  /**
   * Construct and simulate a get_voter_weight transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the recorded voting weight for `voter` on `proposal_id` (read-only view).
   *
   * Returns `Ok(0)` for an address that has not voted on the proposal, and
   * [`ForgeError::NotFound`] for an unknown proposal id.
   */
  get_voter_weight: ({proposal_id, voter}: {proposal_id: u64, voter: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<i128>>>

  /**
   * Construct and simulate a get_voting_power transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Return the effective voting power of `account` (read-only).
   *
   * Effective power = own locked balance + sum of delegated-in weight
   * (transitively, via BFS), minus own balance when the account has
   * delegated its weight away. Wallet balances do not count.
   */
  get_voting_power: ({account}: {account: string}, options?: MethodOptions) => Promise<AssembledTransaction<i128>>

  /**
   * Construct and simulate a get_voting_start transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the timestamp when voting starts for a proposal.
   */
  get_voting_start: ({proposal_id}: {proposal_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<u64>>>

  /**
   * Construct and simulate a get_abstain_votes transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the abstain weight for a proposal.
   */
  get_abstain_votes: ({proposal_id}: {proposal_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<i128>>>

  /**
   * Construct and simulate a get_vote_snapshot transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the vote-power snapshot for `voter` on `proposal_id` (read-only view).
   *
   * Exposes the snapshot ledger sequence, timestamp, and immutable recorded
   * weight. For a non-voter on an existing proposal, returns `has_voted: false`,
   * `support: None`, `weight: 0`, and the proposal's creation snapshot ledger
   * and timestamp. Returns [`ForgeError::NotFound`] for an unknown proposal.
   */
  get_vote_snapshot: ({proposal_id, voter}: {proposal_id: u64, voter: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<VoteSnapshot>>>

  /**
   * Construct and simulate a get_config_summary transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Return a read-only summary of token, governance address, policy, and bond config.
   *
   * Does not extend storage TTL or mutate contract state.
   */
  get_config_summary: (options?: MethodOptions) => Promise<AssembledTransaction<GovernanceConfigSummary>>

  /**
   * Construct and simulate a get_proposal_count transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Return the total number of proposals created (read-only view).
   */
  get_proposal_count: (options?: MethodOptions) => Promise<AssembledTransaction<u64>>

  /**
   * Construct and simulate a get_total_deposits transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Governance tokens locked by all accounts (read-only).
   */
  get_total_deposits: (options?: MethodOptions) => Promise<AssembledTransaction<i128>>

  /**
   * Construct and simulate a propose_with_delay transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Create a proposal with an explicit voting start delay.
   */
  propose_with_delay: ({proposer, target, action, delay, duration, requires, conflicts_with}: {proposer: string, target: string, action: Buffer, delay: u64, duration: u64, requires: Array<u64>, conflicts_with: Option<u64>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<u64>>>

  /**
   * Construct and simulate a get_proposal_policy transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the snapshotted governance policy for a proposal.
   */
  get_proposal_policy: ({proposal_id}: {proposal_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<GovernancePolicy>>>

  /**
   * Construct and simulate a get_proposal_status transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read a read-only proposal status summary (read-only view).
   *
   * Pure view: never writes storage, extends TTLs, or emits events. An
   * unknown proposal yields [`ForgeError::NotFound`]. A `Succeeded`
   * proposal is executable once voting has closed and all dependencies
   * are satisfied; it stays retryable while its bond is still in custody
   * and no dependency has permanently blocked execution.
   */
  get_proposal_status: ({proposal_id}: {proposal_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<ProposalStatus>>>

  /**
   * Construct and simulate a get_proposals_batch transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Look up up to [`MAX_BATCH_PROPOSAL_LOOKUP`] proposals by ID in the order given.
   * Missing IDs yield [`ProposalLookupResult::Missing`] instead of failing the call.
   */
  get_proposals_batch: ({proposal_ids}: {proposal_ids: Array<u64>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<Array<ProposalLookupResult>>>>

  /**
   * Construct and simulate a get_voting_power_at transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Weight `account` could cast on `proposal_id` right now (read-only).
   */
  get_voting_power_at: ({proposal_id, account}: {proposal_id: u64, account: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<i128>>>

  /**
   * Construct and simulate a proposals_for_voter transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Return indexed proposal ids in first-vote order (oldest first).
   *
   * `cursor` is a zero-based offset; `limit` is clamped to
   * [`MAX_VOTER_PAGE_SIZE`]. An unknown voter, zero limit or exhausted
   * cursor returns an empty page. Revisions leave the index unchanged.
   * This read-only view indexes first votes cast after the feature is
   * installed; earlier votes remain accessible through `has_voted`.
   */
  proposals_for_voter: ({voter, cursor, limit}: {voter: string, cursor: u32, limit: u32}, options?: MethodOptions) => Promise<AssembledTransaction<VoterProposalsPage>>

  /**
   * Construct and simulate a revise_vote_abstain transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Revise a for/against vote to abstain. The recorded weight moves from
   * the for/against tally into abstain, which remains participation-only.
   */
  revise_vote_abstain: ({proposal_id, voter}: {proposal_id: u64, voter: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_snapshot_balance transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Balance `account` carries on `proposal_id` (read-only).
   */
  get_snapshot_balance: ({proposal_id, account}: {proposal_id: u64, account: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<i128>>>

  /**
   * Construct and simulate a get_governance_policy transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the active governance policy.
   */
  get_governance_policy: (options?: MethodOptions) => Promise<AssembledTransaction<Result<GovernancePolicy>>>

  /**
   * Construct and simulate a get_proposal_snapshot transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the proposal-level snapshot metadata (snapshot ledger sequence and
   * timestamp recorded when `proposal_id` was created).
   *
   * # Errors
   *
   * * [`ForgeError::NotFound`] — no proposal with this id.
   */
  get_proposal_snapshot: ({proposal_id}: {proposal_id: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<ProposalSnapshot>>>

  /**
   * Construct and simulate a set_governance_policy transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Configure quorum basis points, minimum participation and voting period.
   *
   * Requires governance authorization.
   */
  set_governance_policy: ({quorum_bps, min_participation, voting_period}: {quorum_bps: u32, min_participation: i128, voting_period: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_max_open_proposals transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the configured maximum; an absent setting means unlimited.
   */
  get_max_open_proposals: (options?: MethodOptions) => Promise<AssembledTransaction<Option<u32>>>

  /**
   * Construct and simulate a revise_vote_to_abstain transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  revise_vote_to_abstain: ({proposal_id, voter}: {proposal_id: u64, voter: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a set_governance_address transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Propose a governance address change. The proposed address must accept
   * before it can update governance policies.
   */
  set_governance_address: ({governance}: {governance: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a set_max_open_proposals transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Configure the maximum number of open proposals per proposer.
   * Passing `None` restores the default unlimited behavior.
   */
  set_max_open_proposals: ({maximum}: {maximum: Option<u32>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_vote_revision_count transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * How many times `voter` revised their vote on `proposal_id` via
   * [`Self::revise_vote`] (0 if never revised or never voted).
   *
   * Returns [`ForgeError::NotFound`] if `proposal_id` does not exist.
   */
  get_vote_revision_count: ({proposal_id, voter}: {proposal_id: u64, voter: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<u32>>>

  /**
   * Construct and simulate a accept_governance_address transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Accept a pending governance address change.
   *
   * Only the exact proposed address can accept. The active address remains
   * unchanged until this call succeeds.
   */
  accept_governance_address: ({governance}: {governance: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_active_proposal_count transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read how many proposals `proposer` has open (not yet finalized, cancelled, or defeated).
   */
  get_active_proposal_count: ({proposer}: {proposer: string}, options?: MethodOptions) => Promise<AssembledTransaction<u32>>

  /**
   * Construct and simulate a get_proposals_by_proposer transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read a bounded page of proposal IDs created by `proposer`.
   *
   * `cursor` is the zero-based offset in the append-only proposer index.
   * A zero limit or a limit above [`MAX_PROPOSALS_BY_PROPOSER_PAGE_SIZE`]
   * is rejected.
   */
  get_proposals_by_proposer: ({proposer, cursor, limit}: {proposer: string, cursor: u64, limit: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Result<ProposalIdsPage>>>

  /**
   * Construct and simulate a get_execution_grace_period transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  get_execution_grace_period: (options?: MethodOptions) => Promise<AssembledTransaction<u64>>

  /**
   * Construct and simulate a get_proposal_ids_by_status transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the ids of proposals whose current status matches `state`
   * (read-only view).
   *
   * The status of each proposal is read through [`Self::get_proposal_status`],
   * so the filter always agrees with that view. Work is bounded by the page
   * size: at most `limit` consecutive proposal ids after `offset` are
   * examined, and the matching ids among them are returned in ascending
   * order. A page can therefore be shorter than `limit` (or empty) while
   * more matches exist on later pages; keep paging until `offset` reaches
   * `get_proposal_count`.
   *
   * Bounds clamping:
   * - `limit == 0` returns `ForgeError::InvalidInput`.
   * - If `offset >= total`, returns an empty `Vec`.
   */
  get_proposal_ids_by_status: ({state, offset, limit}: {state: ProposalState, offset: u32, limit: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Result<Array<u64>>>>

  /**
   * Construct and simulate a set_execution_grace_period transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  set_execution_grace_period: ({grace_seconds}: {grace_seconds: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_supermajority_threshold transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the currently configured supermajority threshold in basis points, if set.
   */
  get_supermajority_threshold: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Option<u32>>>>

  /**
   * Construct and simulate a set_supermajority_threshold transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Configure or clear an optional supermajority approval threshold in basis points (5000..=10000).
   */
  set_supermajority_threshold: ({threshold_bps}: {threshold_bps: Option<u32>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_min_proposer_voting_power transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  get_min_proposer_voting_power: (options?: MethodOptions) => Promise<AssembledTransaction<i128>>

  /**
   * Construct and simulate a set_min_proposer_voting_power transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  set_min_proposer_voting_power: ({minimum}: {minimum: i128}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_pending_governance_address transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the currently proposed governance address, if any.
   */
  get_pending_governance_address: (options?: MethodOptions) => Promise<AssembledTransaction<Option<string>>>

  /**
   * Construct and simulate a cancel_governance_address_change transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Cancel a pending governance address change. Only current governance
   * may cancel it.
   */
  cancel_governance_address_change: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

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
      new ContractSpec([ "AAAAAQAAAM9UaGUgb25lLXRpbWUgcHJvcG9zYWwtYm9uZCBjb25maWd1cmF0aW9uLgoKV3JpdHRlbiBvbmNlIGJ5IFtgRGFvR292ZXJuYW5jZTo6Y29uZmlndXJlX2JvbmRgXSBhbmQgaW1tdXRhYmxlCmFmdGVyd2FyZHM7IHJlYWQgYnkgYHByb3Bvc2VgICh3aGF0IHRvIHB1bGwpIGFuZCBieSB0aGUgdGVybWluYWwKdHJhbnNpdGlvbnMgKHdoZXJlIGEgZm9yZmVpdCBnb2VzKS4AAAAAAAAAAApCb25kQ29uZmlnAAAAAAADAAAAOEFtb3VudCBvZiBgdG9rZW5gIHB1bGxlZCBmcm9tIHRoZSBwcm9wb3NlciBvbiBgcHJvcG9zZWAuAAAABmFtb3VudAAAAAAACwAAADBTRVAtNDEgdG9rZW4gZXZlcnkgcHJvcG9zYWwgbXVzdCBwb3N0IGFzIGEgYm9uZC4AAAAFdG9rZW4AAAAAAAATAAAAZFJlY2VpdmVzIGJvbmRzIGZvcmZlaXRlZCBieSBkZWZlYXRlZCBwcm9wb3NhbHMuIE5ldmVyIHJlY2VpdmVzCnJlZnVuZHMgYW5kIGhvbGRzIG5vIG90aGVyIGF1dGhvcml0eS4AAAAIdHJlYXN1cnkAAAAT",
        "AAAAAgAAADJMaWZlY3ljbGUgc3RhdGUgb2YgdGhlIGJvbmQgcG9zdGVkIGZvciBhIHByb3Bvc2FsLgAAAAAAAAAAAAlCb25kU3RhdGUAAAAAAAADAAAAAAAAAFBIZWxkIGJ5IHRoaXMgY29udHJhY3Qgc2luY2UgYHByb3Bvc2VgOyB0aGUgb25seSBzdGF0ZSBhIGxpdmUKcHJvcG9zYWwgY2FuIGJlIGluLgAAAAZQb3N0ZWQAAAAAAAAAAABYUmV0dXJuZWQgdG8gdGhlIHByb3Bvc2VyIHdoZW4gdGhlIHByb3Bvc2FsIHJlYWNoZWQgYEV4ZWN1dGVkYCBvcgpgQ2FuY2VsbGVkYCAodGVybWluYWwpLgAAAAhSZWZ1bmRlZAAAAAAAAABMU2VudCB0byB0aGUgY29uZmlndXJlZCB0cmVhc3VyeSB3aGVuIHRoZSBwcm9wb3NhbCB3YXMgYERlZmVhdGVkYAoodGVybWluYWwpLgAAAAlGb3JmZWl0ZWQAAAA=",
        "AAAAAQAAAEhEZXBlbmRlbmN5IGVkZ2VzIGV4cG9zZWQgdG8gaW5kZXhlcnMgaW5kZXBlbmRlbnRseSBvZiB0aGUgZnVsbCBwcm9wb3NhbC4AAAAAAAAADkRlcGVuZGVuY3lWaWV3AAAAAAACAAAALlByb3Bvc2FsIHdob3NlIGV4ZWN1dGlvbiBibG9ja3MgdGhpcyBwcm9wb3NhbC4AAAAAAA5jb25mbGljdHNfd2l0aAAAAAAD6AAAAAYAAAAiUHJvcG9zYWxzIHRoYXQgbXVzdCBleGVjdXRlIGZpcnN0LgAAAAAACHJlcXVpcmVzAAAD6gAAAAY=",
        "AAAAAQAAAFZSZWFkLW9ubHkgc25hcHNob3Qgb2YgREFPIHZvdGluZyB0b2tlbiwgZ292ZXJuYW5jZSBhdXRob3JpdHksIHBvbGljeSwgYW5kIGJvbmQgY29uZmlnLgAAAAAAAAAAABdHb3Zlcm5hbmNlQ29uZmlnU3VtbWFyeQAAAAAHAAAALUNvbmZpZ3VyZWQgYm9uZCBhbW91bnQgKDAgd2hlbiB1bmNvbmZpZ3VyZWQpLgAAAAAAAAtib25kX2Ftb3VudAAAAAALAAAAMVdoZXRoZXIgcHJvcG9zYWwgYm9uZCBjb25maWd1cmF0aW9uIGhhcyBiZWVuIHNldC4AAAAAAAAPYm9uZF9jb25maWd1cmVkAAAAAAEAAAAtQ29uZmlndXJlZCBib25kIHRva2VuIGFkZHJlc3MsIGlmIGNvbmZpZ3VyZWQuAAAAAAAACmJvbmRfdG9rZW4AAAAAA+gAAAATAAAAMENvbmZpZ3VyZWQgYm9uZCB0cmVhc3VyeSBhZGRyZXNzLCBpZiBjb25maWd1cmVkLgAAAA1ib25kX3RyZWFzdXJ5AAAAAAAD6AAAABMAAAAmQ29uZmlndXJlZCBnb3Zlcm5hbmNlIGFkZHJlc3MsIGlmIHNldC4AAAAAAApnb3Zlcm5hbmNlAAAAAAPoAAAAEwAAADRDb25maWd1cmVkIGdvdmVybmFuY2UgdG9rZW4gYWRkcmVzcywgaWYgaW5pdGlhbGl6ZWQuAAAAEGdvdmVybmFuY2VfdG9rZW4AAAPoAAAAEwAAAEBBY3RpdmUgZ292ZXJuYW5jZSBwb2xpY3kgKGRlZmF1bHRzIHRvIHplcm9lZCBmaWVsZHMgd2hlbiB1bnNldCkuAAAABnBvbGljeQAAAAAH0AAAABBHb3Zlcm5hbmNlUG9saWN5",
        "AAAAAQAAAEVBdXRoZW50aWNhdGVkIGdvdmVybmFuY2UgcG9saWN5IGNvbnRyb2xsaW5nIHByb3Bvc2FsIGxpZmVjeWNsZSBydWxlcy4AAAAAAAAAAAAAEEdvdmVybmFuY2VQb2xpY3kAAAADAAAAQ01pbmltdW0gdG90YWwgdm90ZXMgY2FzdCAoZm9yICsgYWdhaW5zdCkgcmVxdWlyZWQgZm9yIGZpbmFsaXphdGlvbi4AAAAAEW1pbl9wYXJ0aWNpcGF0aW9uAAAAAAAACwAAAENRdW9ydW0gcmVxdWlyZWQgZm9yIHByb3Bvc2FsIGFwcHJvdmFsIGluIGJhc2lzIHBvaW50cyAoMC4uPTEwXzAwMCkuAAAAAApxdW9ydW1fYnBzAAAAAAAEAAAANERlZmF1bHQgb3IgZW5mb3JjZWQgdm90aW5nIHdpbmRvdyBsZW5ndGggaW4gc2Vjb25kcy4AAAANdm90aW5nX3BlcmlvZAAAAAAAAAY=",
        "AAAAAQAAAB1BIHNpbmdsZSBnb3Zlcm5hbmNlIHByb3Bvc2FsLgAAAAAAAAAAAAAIUHJvcG9zYWwAAAANAAAAJUVuY29kZWQgYWN0aW9uIHRvIGV4ZWN1dGUgb24gc3VjY2Vzcy4AAAAAAAAGYWN0aW9uAAAAAAAOAAAANVRhbGx5IG9mICJhZ2FpbnN0IiB2b3RlcyAoaW4gZ292ZXJuYW5jZS10b2tlbiB1bml0cykuAAAAAAAADWFnYWluc3Rfdm90ZXMAAAAAAAALAAAAYkJvbmQgYW1vdW50IHBvc3RlZCBhdCBjcmVhdGlvbjsgdGhlIGV4YWN0IGZpZ3VyZSByZWZ1bmRlZCBvcgpmb3JmZWl0ZWQgb24gdGhlIHRlcm1pbmFsIHRyYW5zaXRpb24uAAAAAAALYm9uZF9hbW91bnQAAAAACwAAAGhMaWZlY3ljbGUgb2YgdGhpcyBwcm9wb3NhbCdzIGJvbmQuIE1vdmVzIGluIHRoZSBzYW1lIGZyYW1lIGFzIHRoZQp0ZXJtaW5hbCBwcm9wb3NhbCBzdGF0ZSwgZXhhY3RseSBvbmNlLgAAAApib25kX3N0YXRlAAAAAAfQAAAACUJvbmRTdGF0ZQAAAAAAAFhTRVAtNDEgdG9rZW4gdGhpcyBwcm9wb3NhbCdzIGJvbmQgd2FzIHBvc3RlZCBpbiAodGhlIGNvbmZpZ3VyZWQKdG9rZW4gYXQgY3JlYXRpb24gdGltZSkuAAAACmJvbmRfdG9rZW4AAAAAABMAAAApUHJvcG9zYWwgd2hvc2UgZXhlY3V0aW9uIGJsb2NrcyB0aGlzIG9uZS4AAAAAAAAOY29uZmxpY3RzX3dpdGgAAAAAA+gAAAAGAAAAMVRhbGx5IG9mICJmb3IiIHZvdGVzIChpbiBnb3Zlcm5hbmNlLXRva2VuIHVuaXRzKS4AAAAAAAAJZm9yX3ZvdGVzAAAAAAAACwAAACdTdGFibGUgaWRlbnRpZmllciBhc3NpZ25lZCBhdCBjcmVhdGlvbi4AAAAAC3Byb3Bvc2FsX2lkAAAAAAYAAAAiQWRkcmVzcyB0aGF0IGNyZWF0ZWQgdGhlIHByb3Bvc2FsLgAAAAAACHByb3Bvc2VyAAAAEwAAACxQcm9wb3NhbHMgdGhhdCBtdXN0IGV4ZWN1dGUgYmVmb3JlIHRoaXMgb25lLgAAAAhyZXF1aXJlcwAAA+oAAAAGAAAADkN1cnJlbnQgc3RhdGUuAAAAAAAFc3RhdGUAAAAAAAfQAAAADVByb3Bvc2FsU3RhdGUAAAAAAAAyVGFyZ2V0IGNvbnRyYWN0IHRvIGludm9rZSBvbiBzdWNjZXNzZnVsIGV4ZWN1dGlvbi4AAAAAAAZ0YXJnZXQAAAAAABMAAAAoTGVkZ2VyIHRpbWVzdGFtcCBhdCB3aGljaCB2b3RpbmcgY2xvc2VzLgAAAAt2b3RpbmdfZW5kcwAAAAAG",
        "AAAAAQAAADdBIGJvdW5kZWQgcGFnZSBvZiBwcm9wb3NhbCBJRHMgY3JlYXRlZCBieSBvbmUgcHJvcG9zZXIuAAAAAAAAAAAPUHJvcG9zYWxJZHNQYWdlAAAAAAIAAABET2Zmc2V0IHRvIHBhc3MgYXMgdGhlIG5leHQgY3Vyc29yLCBvciBgTm9uZWAgd2hlbiB0aGUgcGFnZSBpcyBmaW5hbC4AAAALbmV4dF9jdXJzb3IAAAAD6AAAAAYAAAAfUHJvcG9zYWwgSURzIGluIGNyZWF0aW9uIG9yZGVyLgAAAAAMcHJvcG9zYWxfaWRzAAAD6gAAAAY=",
        "AAAAAgAAAElUeXBlZCBwZXItaXRlbSByZXN1bHQgcmV0dXJuZWQgYnkgW2BEYW9Hb3Zlcm5hbmNlOjpnZXRfcHJvcG9zYWxzX2JhdGNoYF0uAAAAAAAAAAAAABRQcm9wb3NhbExvb2t1cFJlc3VsdAAAAAIAAAABAAAAJFByb3Bvc2FsIGZvdW5kIGZvciB0aGUgcmVxdWVzdGVkIElELgAAAAVGb3VuZAAAAAAAAAEAAAfQAAAACFByb3Bvc2FsAAAAAQAAAChObyBwcm9wb3NhbCBleGlzdHMgZm9yIHRoZSByZXF1ZXN0ZWQgSUQuAAAAB01pc3NpbmcAAAAAAQAAAAY=",
        "AAAAAQAAAD9TbmFwc2hvdCBsZWRnZXIgc2VxdWVuY2UgYW5kIHRpbWVzdGFtcCByZWNvcmRlZCBmb3IgYSBwcm9wb3NhbC4AAAAAAAAAABBQcm9wb3NhbFNuYXBzaG90AAAAAwAAABRQcm9wb3NhbCBpZGVudGlmaWVyLgAAAAtwcm9wb3NhbF9pZAAAAAAGAAAAOUxlZGdlciBzZXF1ZW5jZSBudW1iZXIgYXQgd2hpY2ggdGhlIHByb3Bvc2FsIHdhcyBjcmVhdGVkLgAAAAAAAA9zbmFwc2hvdF9sZWRnZXIAAAAABAAAADNMZWRnZXIgdGltZXN0YW1wIGF0IHdoaWNoIHRoZSBwcm9wb3NhbCB3YXMgY3JlYXRlZC4AAAAAEnNuYXBzaG90X3RpbWVzdGFtcAAAAAAABg==",
        "AAAAAgAAAClMaWZlY3ljbGUgc3RhdGUgb2YgYSBnb3Zlcm5hbmNlIHByb3Bvc2FsLgAAAAAAAAAAAAANUHJvcG9zYWxTdGF0ZQAAAAAAAAgAAAAAAAAAEE9wZW4gZm9yIHZvdGluZy4AAAAGQWN0aXZlAAAAAAAAAAAAIUFwcHJvdmVkIGFuZCByZWFkeSBmb3IgZXhlY3V0aW9uLgAAAAAAAAlTdWNjZWVkZWQAAAAAAAAAAAAAFFJlamVjdGVkIG9yIGV4cGlyZWQuAAAACERlZmVhdGVkAAAAAAAAACpTdWNjZXNzZnVsbHkgZXhlY3V0ZWQgb24tY2hhaW4gKHRlcm1pbmFsKS4AAAAAAAhFeGVjdXRlZAAAAAAAAAAxUXVldWVkIGZvciBkZWxheWVkIGV4ZWN1dGlvbiAob3B0aW9uYWwgdGltZWxvY2spLgAAAAAAAAZRdWV1ZWQAAAAAAAAAAABDV2l0aGRyYXduIGJ5IHRoZSBwcm9wb3NlciBiZWZvcmUgZXhlY3V0aW9uOyB0ZXJtaW5hbCBhbmQgaW1tdXRhYmxlLgAAAAAJQ2FuY2VsbGVkAAAAAAAAAAAAAEdWZXRvZWQgYnkgdGhlIGd1YXJkaWFuIGFmdGVyIHN1Y2NlZWRpbmcgYW5kIGJlZm9yZSBleGVjdXRpb247IHRlcm1pbmFsLgAAAAAGVmV0b2VkAAAAAAAAAAAAPkEgc3VjY2VlZGVkIHByb3Bvc2FsIHdhcyBub3QgZXhlY3V0ZWQgd2l0aGluIGl0cyBncmFjZSBwZXJpb2QuAAAAAAAHRXhwaXJlZAA=",
        "AAAAAQAAANNBIHJlYWQtb25seSBzdW1tYXJ5IG9mIGEgcHJvcG9zYWwncyByZWFkaW5lc3Mgc3RhdGUuCgpSZXR1cm5lZCBieSBbYFNvcm9iYW5Gb3JnZURhb0dvdmVybmFuY2U6OmdldF9wcm9wb3NhbF9zdGF0dXNgXS4KRGlzdGluZ3Vpc2hlcyBleGVjdXRhYmxlLCByZXRyeWFibGUsIGV4cGlyZWQsIHJlamVjdGVkLCBhbmQgdGVybWluYWwKc3RhdGVzIHdoZXJlIGFwcGxpY2FibGUuAAAAAAAAAAAOUHJvcG9zYWxTdGF0dXMAAAAAAAcAAAAzVGFsbHkgb2YgImFnYWluc3QiIHZvdGVzIGluIGdvdmVybmFuY2UtdG9rZW4gdW5pdHMuAAAAAA1hZ2FpbnN0X3ZvdGVzAAAAAAAACwAAAC9UYWxseSBvZiAiZm9yIiB2b3RlcyBpbiBnb3Zlcm5hbmNlLXRva2VuIHVuaXRzLgAAAAAJZm9yX3ZvdGVzAAAAAAAACwAAAG1XaGV0aGVyIHRoZSBwcm9wb3NhbCBjYW4gYmUgZXhlY3V0ZWQgbm93IChpLmUuIGBTdWNjZWVkZWRgIHdpdGgKZGVwZW5kZW5jaWVzIG1ldCBhbmQgdm90aW5nIGRlYWRsaW5lIHBhc3NlZCkuAAAAAAAADWlzX2V4ZWN1dGFibGUAAAAAAAABAAAAgVdoZXRoZXIgdGhlIHByb3Bvc2FsIGlzIGluIGEgcmV0cnlhYmxlIHN0YXRlIChlLmcuIGBTdWNjZWVkZWRgIHdob3NlCnRhcmdldCBpbnZvY2F0aW9uIHByZXZpb3VzbHkgZmFpbGVkOyBib25kIHN0aWxsIGluIGN1c3RvZHkpLgAAAAAAAAxpc19yZXRyeWFibGUAAAABAAAAG1VuaXF1ZSBwcm9wb3NhbCBpZGVudGlmaWVyLgAAAAALcHJvcG9zYWxfaWQAAAAABgAAAChDdXJyZW50IGxpZmVjeWNsZSBzdGF0ZSBvZiB0aGUgcHJvcG9zYWwuAAAABXN0YXRlAAAAAAAH0AAAAA1Qcm9wb3NhbFN0YXRlAAAAAAAASExlZGdlciB0aW1lc3RhbXAgYXQgd2hpY2ggdm90aW5nIGNsb3NlcyAoMCBpZiBwcm9wb3NhbCBpcyBub3QgYEFjdGl2ZWApLgAAAAt2b3RpbmdfZW5kcwAAAAAG",
        "AAAAAQAAAK9JbW11dGFibGUgcmVjZWlwdCBmb3IgYSBzaW5nbGUgcHJvcG9zYWwgdm90ZS4KCmBzdXBwb3J0YCBhbmQgYHdlaWdodGAgYXJlIHRoZSB2YWx1ZXMgcmVjb3JkZWQgYXQgdm90ZSB0aW1lLiBUaGV5IGFyZSBuZXZlcgpyZWNhbGN1bGF0ZWQgZnJvbSB0aGUgdm90ZXIncyBjdXJyZW50IHRva2VuIGJhbGFuY2UuAAAAAAAAAAALVm90ZVJlY2VpcHQAAAAAAwAAAC9XaGV0aGVyIHRoaXMgdm90ZXIgY2FzdCBhIHZvdGUgb24gdGhlIHByb3Bvc2FsLgAAAAAJaGFzX3ZvdGVkAAAAAAAAAQAAAINSZWNvcmRlZCBkaXJlY3Rpb246IGBTb21lKHRydWUpYCBmb3IsIGBTb21lKGZhbHNlKWAgYWdhaW5zdC4KYE5vbmVgIG1lYW5zIG5vIHZvdGUgd2FzIHJlY29yZGVkLiBBYnN0YWluIGlzIG5vdCBzdXBwb3J0ZWQgYnkgYHZvdGVgLgAAAAAHc3VwcG9ydAAAAAPoAAAAAQAAADlHb3Zlcm5hbmNlLXRva2VuIGJhbGFuY2UgcmVjb3JkZWQgd2hlbiB0aGUgdm90ZSB3YXMgY2FzdC4AAAAAAAAGd2VpZ2h0AAAAAAAL",
        "AAAAAQAAAMtSZWFkLW9ubHkgdm90ZS1wb3dlciBzbmFwc2hvdCBmb3IgYSB2b3RlciBvbiBhIHByb3Bvc2FsLgoKRXhwb3NlcyB0aGUgc25hcHNob3QgbGVkZ2VyIGFuZCB0aW1lc3RhbXAgYWxvbmdzaWRlIHRoZSBpbW11dGFibGUgd2VpZ2h0CnJlY29yZGVkIHdoZW4gdGhlIHZvdGUgd2FzIGNhc3QgKG9yIGAwYCB3aGVuIHRoZSBhZGRyZXNzIGhhcyBub3Qgdm90ZWQpLgAAAAAAAAAADFZvdGVTbmFwc2hvdAAAAAYAAAAvV2hldGhlciB0aGlzIHZvdGVyIGNhc3QgYSB2b3RlIG9uIHRoZSBwcm9wb3NhbC4AAAAACWhhc192b3RlZAAAAAAAAAEAAAAUUHJvcG9zYWwgaWRlbnRpZmllci4AAAALcHJvcG9zYWxfaWQAAAAABgAAAC9MZWRnZXIgc2VxdWVuY2Ugd2hlbiB0aGUgc25hcHNob3Qgd2FzIHJlY29yZGVkLgAAAAAPc25hcHNob3RfbGVkZ2VyAAAAAAQAAAAwTGVkZ2VyIHRpbWVzdGFtcCB3aGVuIHRoZSBzbmFwc2hvdCB3YXMgcmVjb3JkZWQuAAAAEnNuYXBzaG90X3RpbWVzdGFtcAAAAAAABgAAAFdSZWNvcmRlZCB2b3RlIGRpcmVjdGlvbiAoYFNvbWUodHJ1ZSlgIGZvciwgYFNvbWUoZmFsc2UpYCBhZ2FpbnN0LCBgTm9uZWAgaWYgbm90IHZvdGVkKS4AAAAAB3N1cHBvcnQAAAAD6AAAAAEAAAAsUmVjb3JkZWQgdm90aW5nIHdlaWdodCAoYDBgIGZvciBub24tdm90ZXJzKS4AAAAGd2VpZ2h0AAAAAAAL",
        "AAAAAQAAADVBIHBhZ2Ugb2YgcHJvcG9zYWxzIG9uIHdoaWNoIGEgdm90ZXIgaGFzIGNhc3QgYSB2b3RlLgAAAAAAAAAAAAASVm90ZXJQcm9wb3NhbHNQYWdlAAAAAAADAAAAMFByb3Bvc2FsIGlkcyBpbiBmaXJzdC12b3RlIG9yZGVyIChvbGRlc3QgZmlyc3QpLgAAAANpZHMAAAAD6gAAAAYAAAA+T2Zmc2V0IGZvciB0aGUgbmV4dCBwYWdlLCBvciBgTm9uZWAgYXQgdGhlIGVuZCBvZiB0aGUgaGlzdG9yeS4AAAAAAAtuZXh0X2N1cnNvcgAAAAPoAAAABAAAACdUb3RhbCBpbmRleGVkIHByb3Bvc2FscyBmb3IgdGhpcyB2b3Rlci4AAAAABXRvdGFsAAAAAAAABA==",
        "AAAAAAAAAAAAAAANX19jb25zdHJ1Y3RvcgAAAAAAAAEAAAAAAAAABWFkbWluAAAAAAAAEwAAAAA=",
        "AAAAAAAAAAAAAAAMYWJzdGFpbl92b3RlAAAAAgAAAAAAAAALcHJvcG9zYWxfaWQAAAAABgAAAAAAAAAFdm90ZXIAAAAAAAATAAAAAQAAA+kAAAACAAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAAJdBY2NlcHQgYSBwZW5kaW5nIGdvdmVybmFuY2UgYWRkcmVzcyBjaGFuZ2UuCgpPbmx5IHRoZSBleGFjdCBwcm9wb3NlZCBhZGRyZXNzIGNhbiBhY2NlcHQuIFRoZSBhY3RpdmUgYWRkcmVzcyByZW1haW5zCnVuY2hhbmdlZCB1bnRpbCB0aGlzIGNhbGwgc3VjY2VlZHMuAAAAABlhY2NlcHRfZ292ZXJuYW5jZV9hZGRyZXNzAAAAAAAAAQAAAAAAAAAKZ292ZXJuYW5jZQAAAAAAEwAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAFJDYW5jZWwgYSBwZW5kaW5nIGdvdmVybmFuY2UgYWRkcmVzcyBjaGFuZ2UuIE9ubHkgY3VycmVudCBnb3Zlcm5hbmNlCm1heSBjYW5jZWwgaXQuAAAAAAAgY2FuY2VsX2dvdmVybmFuY2VfYWRkcmVzc19jaGFuZ2UAAAAAAAAAAQAAA+kAAAACAAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAAxRXaXRoZHJhdyBhbiBhY3RpdmUgcHJvcG9zYWwgYmVmb3JlIGl0IGlzIGV4ZWN1dGVkLgoKUmVxdWlyZXMgdGhlIG9yaWdpbmFsIHByb3Bvc2VyLiBBIHByb3Bvc2FsIG1heSBiZSBjYW5jZWxsZWQgZXZlbiBhZnRlcgp2b3RpbmcgZW5kcyBhbmQgcXVvcnVtIGlzIG1ldCwgYXMgbG9uZyBhcyBpdCBoYXMgbm90IGJlZW4gZXhlY3V0ZWQgKG9yCmFscmVhZHkgY2FuY2VsbGVkKS4gQSBjYW5jZWxsZWQgcHJvcG9zYWwgaXMgdGVybWluYWw6IGZ1cnRoZXIgdm90ZXMgYW5kCmV4ZWN1dGlvbiBhcmUgcmVqZWN0ZWQsIGFuZCBpdHMgb3Blbi1wcm9wb3NhbCBzbG90IGlzIGZyZWVkLgoKVGhlIGJvbmQgaXMgcmVmdW5kZWQgdG8gdGhlIHByb3Bvc2VyIGluIHRoaXMgc2FtZSBjYWxsOiB0cmFuc2ZlcgpmaXJzdCwgdGhlbiB0aGUgYENhbmNlbGxlZGAgc3RhdGUgd3JpdGUg4oCUIGEgZmFpbGVkIHJlZnVuZCBzdXJmYWNlcwpgVG9rZW5UcmFuc2ZlckZhaWxlZGAgd2l0aCB0aGUgcHJvcG9zYWwgc3RpbGwgYEFjdGl2ZWAuCgoqIFtgRm9yZ2VFcnJvcjo6Tm90Rm91bmRgXSDigJQgbm8gcHJvcG9zYWwgd2l0aCB0aGlzIGlkLgoqIFtgRm9yZ2VFcnJvcjo6VW5hdXRob3JpemVkYF0g4oCUIGBwcm9wb3NlcmAgaXMgbm90IHRoZSBvcmlnaW5hbCBwcm9wb3Nlci4KKiBbYEZvcmdlRXJyb3I6OkludmFsaWRJbnB1dGBdIOKAlCB0aGUgcHJvcG9zYWwgaXMgbm8gbG9uZ2VyIGBBY3RpdmVgLgoqIFtgRm9yZ2VFcnJvcjo6VG9rZW5UcmFuc2ZlckZhaWxlZGBdIOKAlCB0aGUgYm9uZCByZWZ1bmQgZmFpbGVkLgAAAA9jYW5jZWxfcHJvcG9zYWwAAAAAAgAAAAAAAAALcHJvcG9zYWxfaWQAAAAABgAAAAAAAAAIcHJvcG9zZXIAAAATAAAAAQAAA+kAAAACAAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAAAAAAAAOY2FuY2VsX3VwZ3JhZGUAAAAAAAEAAAAAAAAABWFkbWluAAAAAAAAEwAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAQRDb25maWd1cmUgdGhlIHByb3Bvc2FsIGJvbmQgZm9yIHRoZSBmaXJzdCBhbmQgb25seSB0aW1lLgoKUGVybWlzc2lvbmxlc3Mgb25lLXNob3QgKHNlZSBbYFNvcm9iYW5Gb3JnZURhb0dvdmVybmFuY2U6OmNvbmZpZ3VyZV9ib25kYF0pOgp0aGUgZGVwbG95ZXIgY2FsbHMgaXQgaW4gdGhlIGRlcGxveSB0cmFuc2FjdGlvbiBhbmQgdGhlIGNvbmZpZ3VyYXRpb24KbmV2ZXIgY2hhbmdlcyBhZnRlcndhcmRzLCBzbyBubyBwcml2aWxlZ2VkIHJvbGUgZXhpc3RzLgAAAA5jb25maWd1cmVfYm9uZAAAAAAAAwAAAAAAAAAFdG9rZW4AAAAAAAATAAAAAAAAAAZhbW91bnQAAAAAAAsAAAAAAAAACHRyZWFzdXJ5AAAAEwAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAALZEZWxlZ2F0ZSBgZnJvbWAncyB2b3Rpbmcgd2VpZ2h0IHRvIGB0b2AuCgpSZXF1aXJlcyBgZnJvbS5yZXF1aXJlX2F1dGgoKWAuIFNlbGYtZGVsZWdhdGlvbiBhbmQgY3ljbGVzIGFyZSByZWplY3RlZC4KQ2hhaW5zIGxvbmdlciB0aGFuIFtgTUFYX0RFTEVHQVRJT05fREVQVEhgXSBob3BzIGFyZSBhbHNvIHJlamVjdGVkLgAAAAAACGRlbGVnYXRlAAAAAgAAAAAAAAAEZnJvbQAAABMAAAAAAAAAAnRvAAAAAAATAAAAAQAAA+kAAAACAAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAAEBMb2NrIGBhbW91bnRgIGdvdmVybmFuY2UgdG9rZW5zIGZyb20gYGFjY291bnRgIGFzIHZvdGluZyB3ZWlnaHQuAAAADWRlcG9zaXRfdm90ZXMAAAAAAAACAAAAAAAAAAdhY2NvdW50AAAAABMAAAAAAAAABmFtb3VudAAAAAAACwAAAAEAAAPpAAAACwAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAABABGaW5hbGlzZSBhIHByb3Bvc2FsIG9uY2Ugdm90aW5nIGhhcyBlbmRlZCwgYW5kIGV4ZWN1dGUgcGFzc2VkIHByb3Bvc2Fscy4KCkNhbGxhYmxlIGJ5IGFueW9uZSBhZnRlciB0aGUgZGVhZGxpbmUgKHBlcm1pc3Npb25sZXNzIGV4ZWN1dGlvbiksIGFuZArigJQgb24gdGhlIHBhdGhzIHRoYXQgcmVsZWFzZSBhIGJvbmQg4oCUIHBlcm1pc3Npb25sZXNzIGluIHRoZSB0b2tlbgpzZW5zZSB0b286IGNvbnRyYWN0IHNlbGYtYXV0aG9yaXphdGlvbiBjb3ZlcnMgdGhlIG91dGdvaW5nIHRyYW5zZmVyLgoKLSBBbiBgQWN0aXZlYCBwcm9wb3NhbCBwYXN0IGRlYWRsaW5lIHRyYW5zaXRpb25zIHRvIGBTdWNjZWVkZWRgIG9uIGEKc3RyaWN0IG1ham9yaXR5IG9mIGBmb3JgIHZvdGVzICh0aGUgYm9uZCBzdGF5cyBpbiBjdXN0b2R5IHVudGlsIGEKdGVybWluYWwgdHJhbnNpdGlvbiksIGZyZWVpbmcgdGhlIHByb3Bvc2VyJ3Mgb3Blbi1wcm9wb3NhbCBzbG90OyBvcgp0byBgRGVmZWF0ZWRgIG90aGVyd2lzZSDigJQgZm9yZmVpdGluZyB0aGUgYm9uZCB0byB0aGUgdHJlYXN1cnkKKipiZWZvcmUqKiB0aGUgc3RhdGUgd3JpdGUgYW5kIGZyZWVpbmcgdGhlIHNsb3QuCi0gQSBgU3VjY2VlZGVkYCBwcm9wb3NhbCBwZXJmb3JtcyBhIHJlYWwgY3Jvc3MtY29udHJhY3QgY2FsbCB0byBgdGFyZ2V0YAp3aXRoIGBhY3Rpb25gIChgdGFyZ2V0LmV4ZWN1dGUoYWN0aW9uKWApLiBPbiBzdWNjZXNzZnVsIGludm9jYXRpb24sCml0IHJlZnVuZHMgdGhlIGJvbmQgdG8gdGhlIHByb3Bvc2VyLCB0aGVuIHRyYW5zaXRpb25zIHRvIHRoZQp0ZXJtaW5hbCBgRXhlY3V0ZWRgIHN0YXRlIGFuZCBlbWl0cyBhbiBgRXhlY3V0ZWRgIGV2ZW50LgotIElmIHRoZSB0YXJnZXQgaW52b2NhdGlvbiByZXZlcnRzLCBgRm9yZ2VFcnJvcjo6Q29udHJhY3RJbnZvY2F0aW9uRmFpbGVkYAppcyByZXR1cm5lZCBhbmQgdGhlIHByb3Bvc2FsIHJlbWFpbnMgYFN1Y2NlZWRlZGAgKG5vdCBgRXhlY3V0ZWRgKSwKbGVhdmluZyB0YXJnZXQgc3RhdGUgdW5jAAAAB2V4ZWN1dGUAAAAAAQAAAAAAAAALcHJvcG9zYWxfaWQAAAAABgAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAERTZXR0bGUgYSBzdWNjZWVkZWQgcHJvcG9zYWwgd2hvc2UgZXhlY3V0aW9uIGdyYWNlIHBlcmlvZCBoYXMgcGFzc2VkLgAAAA9leHBpcmVfcHJvcG9zYWwAAAAAAQAAAAAAAAALcHJvcG9zYWxfaWQAAAAABgAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAACdSZWFkIHRoZSBhYnN0YWluIHdlaWdodCBmb3IgYSBwcm9wb3NhbC4AAAAAEWdldF9hYnN0YWluX3ZvdGVzAAAAAAAAAQAAAAAAAAALcHJvcG9zYWxfaWQAAAAABgAAAAEAAAPpAAAACwAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAFhSZWFkIGhvdyBtYW55IHByb3Bvc2FscyBgcHJvcG9zZXJgIGhhcyBvcGVuIChub3QgeWV0IGZpbmFsaXplZCwgY2FuY2VsbGVkLCBvciBkZWZlYXRlZCkuAAAAGWdldF9hY3RpdmVfcHJvcG9zYWxfY291bnQAAAAAAAABAAAAAAAAAAhwcm9wb3NlcgAAABMAAAABAAAABA==",
        "AAAAAAAAAK5SZWFkIHRoZSBib25kIGNvbmZpZ3VyYXRpb24gKHJlYWQtb25seSB2aWV3KS4KClJldHVybnMgYEZvcmdlRXJyb3I6Ok5vdEluaXRpYWxpemVkYCB3aGlsZSB0aGUgY29udHJhY3QgaGFzIG5vIGJvbmQKY29uZmlndXJhdGlvbiDigJQgdGhlIHNhbWUgcHJlY29uZGl0aW9uIGBwcm9wb3NlYCBlbmZvcmNlcy4AAAAAAA9nZXRfYm9uZF9jb25maWcAAAAAAAAAAAEAAAPpAAAH0AAAAApCb25kQ29uZmlnAAAAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAIhSZXR1cm4gYSByZWFkLW9ubHkgc3VtbWFyeSBvZiB0b2tlbiwgZ292ZXJuYW5jZSBhZGRyZXNzLCBwb2xpY3ksIGFuZCBib25kIGNvbmZpZy4KCkRvZXMgbm90IGV4dGVuZCBzdG9yYWdlIFRUTCBvciBtdXRhdGUgY29udHJhY3Qgc3RhdGUuAAAAEmdldF9jb25maWdfc3VtbWFyeQAAAAAAAAAAAAEAAAfQAAAAF0dvdmVybmFuY2VDb25maWdTdW1tYXJ5AA==",
        "AAAAAAAAAEVSZXR1cm4gdGhlIGFkZHJlc3MgYGFjY291bnRgIGhhcyBkZWxlZ2F0ZWQgdG8sIG9yIGBOb25lYCAocmVhZC1vbmx5KS4AAAAAAAAMZ2V0X2RlbGVnYXRlAAAAAQAAAAAAAAAHYWNjb3VudAAAAAATAAAAAQAAA+gAAAAT",
        "AAAAAAAAADJSZXR1cm4gYSBwcm9wb3NhbCdzIGRlcGVuZGVuY3kgZWRnZXMgZm9yIGluZGV4ZXJzLgAAAAAAEGdldF9kZXBlbmRlbmNpZXMAAAABAAAAAAAAAAtwcm9wb3NhbF9pZAAAAAAGAAAAAQAAA+kAAAfQAAAADkRlcGVuZGVuY3lWaWV3AAAAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAD1Hb3Zlcm5hbmNlIHRva2VucyBgYWNjb3VudGAgY3VycmVudGx5IGhhcyBsb2NrZWQgKHJlYWQtb25seSkuAAAAAAAAC2dldF9kZXBvc2l0AAAAAAEAAAAAAAAAB2FjY291bnQAAAAAEwAAAAEAAAAL",
        "AAAAAAAAAAAAAAAaZ2V0X2V4ZWN1dGlvbl9ncmFjZV9wZXJpb2QAAAAAAAAAAAABAAAABg==",
        "AAAAAAAAACJSZWFkIHRoZSBhY3RpdmUgZ292ZXJuYW5jZSBwb2xpY3kuAAAAAAAVZ2V0X2dvdmVybmFuY2VfcG9saWN5AAAAAAAAAAAAAAEAAAPpAAAH0AAAABBHb3Zlcm5hbmNlUG9saWN5AAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAADlSZXR1cm4gdGhlIGN1cnJlbnRseSBjb25maWd1cmVkIGd1YXJkaWFuIGFkZHJlc3MsIGlmIGFueS4AAAAAAAAMZ2V0X2d1YXJkaWFuAAAAAAAAAAEAAAPoAAAAEw==",
        "AAAAAAAAAD9SZWFkIHRoZSBjb25maWd1cmVkIG1heGltdW07IGFuIGFic2VudCBzZXR0aW5nIG1lYW5zIHVubGltaXRlZC4AAAAAFmdldF9tYXhfb3Blbl9wcm9wb3NhbHMAAAAAAAAAAAABAAAD6AAAAAQ=",
        "AAAAAAAAAAAAAAAdZ2V0X21pbl9wcm9wb3Nlcl92b3RpbmdfcG93ZXIAAAAAAAAAAAAAAQAAAAs=",
        "AAAAAAAAADdSZWFkIHRoZSBjdXJyZW50bHkgcHJvcG9zZWQgZ292ZXJuYW5jZSBhZGRyZXNzLCBpZiBhbnkuAAAAAB5nZXRfcGVuZGluZ19nb3Zlcm5hbmNlX2FkZHJlc3MAAAAAAAAAAAABAAAD6AAAABM=",
        "AAAAAAAAAC5SZWFkIGEgc3RvcmVkIHByb3Bvc2FsIGJ5IGlkIChyZWFkLW9ubHkgdmlldykuAAAAAAAMZ2V0X3Byb3Bvc2FsAAAAAQAAAAAAAAALcHJvcG9zYWxfaWQAAAAABgAAAAEAAAPpAAAH0AAAAAhQcm9wb3NhbAAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAD5SZXR1cm4gdGhlIHRvdGFsIG51bWJlciBvZiBwcm9wb3NhbHMgY3JlYXRlZCAocmVhZC1vbmx5IHZpZXcpLgAAAAAAEmdldF9wcm9wb3NhbF9jb3VudAAAAAAAAAAAAAEAAAAG",
        "AAAAAAAAAoBSZWFkIHRoZSBpZHMgb2YgcHJvcG9zYWxzIHdob3NlIGN1cnJlbnQgc3RhdHVzIG1hdGNoZXMgYHN0YXRlYAoocmVhZC1vbmx5IHZpZXcpLgoKVGhlIHN0YXR1cyBvZiBlYWNoIHByb3Bvc2FsIGlzIHJlYWQgdGhyb3VnaCBbYFNlbGY6OmdldF9wcm9wb3NhbF9zdGF0dXNgXSwKc28gdGhlIGZpbHRlciBhbHdheXMgYWdyZWVzIHdpdGggdGhhdCB2aWV3LiBXb3JrIGlzIGJvdW5kZWQgYnkgdGhlIHBhZ2UKc2l6ZTogYXQgbW9zdCBgbGltaXRgIGNvbnNlY3V0aXZlIHByb3Bvc2FsIGlkcyBhZnRlciBgb2Zmc2V0YCBhcmUKZXhhbWluZWQsIGFuZCB0aGUgbWF0Y2hpbmcgaWRzIGFtb25nIHRoZW0gYXJlIHJldHVybmVkIGluIGFzY2VuZGluZwpvcmRlci4gQSBwYWdlIGNhbiB0aGVyZWZvcmUgYmUgc2hvcnRlciB0aGFuIGBsaW1pdGAgKG9yIGVtcHR5KSB3aGlsZQptb3JlIG1hdGNoZXMgZXhpc3Qgb24gbGF0ZXIgcGFnZXM7IGtlZXAgcGFnaW5nIHVudGlsIGBvZmZzZXRgIHJlYWNoZXMKYGdldF9wcm9wb3NhbF9jb3VudGAuCgpCb3VuZHMgY2xhbXBpbmc6Ci0gYGxpbWl0ID09IDBgIHJldHVybnMgYEZvcmdlRXJyb3I6OkludmFsaWRJbnB1dGAuCi0gSWYgYG9mZnNldCA+PSB0b3RhbGAsIHJldHVybnMgYW4gZW1wdHkgYFZlY2AuAAAAGmdldF9wcm9wb3NhbF9pZHNfYnlfc3RhdHVzAAAAAAADAAAAAAAAAAVzdGF0ZQAAAAAAB9AAAAANUHJvcG9zYWxTdGF0ZQAAAAAAAAAAAAAGb2Zmc2V0AAAAAAAEAAAAAAAAAAVsaW1pdAAAAAAAAAQAAAABAAAD6QAAA+oAAAAGAAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAADZSZWFkIHRoZSBzbmFwc2hvdHRlZCBnb3Zlcm5hbmNlIHBvbGljeSBmb3IgYSBwcm9wb3NhbC4AAAAAABNnZXRfcHJvcG9zYWxfcG9saWN5AAAAAAEAAAAAAAAAC3Byb3Bvc2FsX2lkAAAAAAYAAAABAAAD6QAAB9AAAAAQR292ZXJuYW5jZVBvbGljeQAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAL9SZWFkIHRoZSBwcm9wb3NhbC1sZXZlbCBzbmFwc2hvdCBtZXRhZGF0YSAoc25hcHNob3QgbGVkZ2VyIHNlcXVlbmNlIGFuZAp0aW1lc3RhbXAgcmVjb3JkZWQgd2hlbiBgcHJvcG9zYWxfaWRgIHdhcyBjcmVhdGVkKS4KCiMgRXJyb3JzCgoqIFtgRm9yZ2VFcnJvcjo6Tm90Rm91bmRgXSDigJQgbm8gcHJvcG9zYWwgd2l0aCB0aGlzIGlkLgAAAAAVZ2V0X3Byb3Bvc2FsX3NuYXBzaG90AAAAAAAAAQAAAAAAAAALcHJvcG9zYWxfaWQAAAAABgAAAAEAAAPpAAAH0AAAABBQcm9wb3NhbFNuYXBzaG90AAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAAXtSZWFkIGEgcmVhZC1vbmx5IHByb3Bvc2FsIHN0YXR1cyBzdW1tYXJ5IChyZWFkLW9ubHkgdmlldykuCgpQdXJlIHZpZXc6IG5ldmVyIHdyaXRlcyBzdG9yYWdlLCBleHRlbmRzIFRUTHMsIG9yIGVtaXRzIGV2ZW50cy4gQW4KdW5rbm93biBwcm9wb3NhbCB5aWVsZHMgW2BGb3JnZUVycm9yOjpOb3RGb3VuZGBdLiBBIGBTdWNjZWVkZWRgCnByb3Bvc2FsIGlzIGV4ZWN1dGFibGUgb25jZSB2b3RpbmcgaGFzIGNsb3NlZCBhbmQgYWxsIGRlcGVuZGVuY2llcwphcmUgc2F0aXNmaWVkOyBpdCBzdGF5cyByZXRyeWFibGUgd2hpbGUgaXRzIGJvbmQgaXMgc3RpbGwgaW4gY3VzdG9keQphbmQgbm8gZGVwZW5kZW5jeSBoYXMgcGVybWFuZW50bHkgYmxvY2tlZCBleGVjdXRpb24uAAAAABNnZXRfcHJvcG9zYWxfc3RhdHVzAAAAAAEAAAAAAAAAC3Byb3Bvc2FsX2lkAAAAAAYAAAABAAAD6QAAB9AAAAAOUHJvcG9zYWxTdGF0dXMAAAAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAPZSZWFkIGEgcGFnaW5hdGVkIHNsaWNlIG9mIHByb3Bvc2FscyBvcmRlcmVkIGJ5IHByb3Bvc2FsIElEIChyZWFkLW9ubHkgdmlldykuCgpCb3VuZHMgY2xhbXBpbmc6Ci0gYGxpbWl0ID09IDBgIHJldHVybnMgYEZvcmdlRXJyb3I6OkludmFsaWRJbnB1dGAuCi0gSWYgYG9mZnNldCA+PSB0b3RhbGAsIHJldHVybnMgYW4gZW1wdHkgYFZlY2AuCi0gUmV0dXJucyBhdCBtb3N0IGBsaW1pdGAgaXRlbXMgd2l0aG91dCBvdmVyZmxvd2luZy4AAAAAAA1nZXRfcHJvcG9zYWxzAAAAAAAAAgAAAAAAAAAGb2Zmc2V0AAAAAAAEAAAAAAAAAAVsaW1pdAAAAAAAAAQAAAABAAAD6QAAA+oAAAfQAAAACFByb3Bvc2FsAAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAAKBMb29rIHVwIHVwIHRvIFtgTUFYX0JBVENIX1BST1BPU0FMX0xPT0tVUGBdIHByb3Bvc2FscyBieSBJRCBpbiB0aGUgb3JkZXIgZ2l2ZW4uCk1pc3NpbmcgSURzIHlpZWxkIFtgUHJvcG9zYWxMb29rdXBSZXN1bHQ6Ok1pc3NpbmdgXSBpbnN0ZWFkIG9mIGZhaWxpbmcgdGhlIGNhbGwuAAAAE2dldF9wcm9wb3NhbHNfYmF0Y2gAAAAAAQAAAAAAAAAMcHJvcG9zYWxfaWRzAAAD6gAAAAYAAAABAAAD6QAAA+oAAAfQAAAAFFByb3Bvc2FsTG9va3VwUmVzdWx0AAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAANNSZWFkIGEgYm91bmRlZCBwYWdlIG9mIHByb3Bvc2FsIElEcyBjcmVhdGVkIGJ5IGBwcm9wb3NlcmAuCgpgY3Vyc29yYCBpcyB0aGUgemVyby1iYXNlZCBvZmZzZXQgaW4gdGhlIGFwcGVuZC1vbmx5IHByb3Bvc2VyIGluZGV4LgpBIHplcm8gbGltaXQgb3IgYSBsaW1pdCBhYm92ZSBbYE1BWF9QUk9QT1NBTFNfQllfUFJPUE9TRVJfUEFHRV9TSVpFYF0KaXMgcmVqZWN0ZWQuAAAAABlnZXRfcHJvcG9zYWxzX2J5X3Byb3Bvc2VyAAAAAAAAAwAAAAAAAAAIcHJvcG9zZXIAAAATAAAAAAAAAAZjdXJzb3IAAAAAAAYAAAAAAAAABWxpbWl0AAAAAAAABAAAAAEAAAPpAAAH0AAAAA9Qcm9wb3NhbElkc1BhZ2UAAAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAADdCYWxhbmNlIGBhY2NvdW50YCBjYXJyaWVzIG9uIGBwcm9wb3NhbF9pZGAgKHJlYWQtb25seSkuAAAAABRnZXRfc25hcHNob3RfYmFsYW5jZQAAAAIAAAAAAAAAC3Byb3Bvc2FsX2lkAAAAAAYAAAAAAAAAB2FjY291bnQAAAAAEwAAAAEAAAPpAAAACwAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAE5SZWFkIHRoZSBjdXJyZW50bHkgY29uZmlndXJlZCBzdXBlcm1ham9yaXR5IHRocmVzaG9sZCBpbiBiYXNpcyBwb2ludHMsIGlmIHNldC4AAAAAABtnZXRfc3VwZXJtYWpvcml0eV90aHJlc2hvbGQAAAAAAAAAAAEAAAPpAAAD6AAAAAQAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAADVHb3Zlcm5hbmNlIHRva2VucyBsb2NrZWQgYnkgYWxsIGFjY291bnRzIChyZWFkLW9ubHkpLgAAAAAAABJnZXRfdG90YWxfZGVwb3NpdHMAAAAAAAAAAAABAAAACw==",
        "AAAAAAAAAAAAAAAPZ2V0X3ZvdGVfcmVhc29uAAAAAAIAAAAAAAAAC3Byb3Bvc2FsX2lkAAAAAAYAAAAAAAAABXZvdGVyAAAAAAAAEwAAAAEAAAPoAAAD7gAAACA=",
        "AAAAAAAAAd5SZWFkIHRoZSBpbW11dGFibGUgdm90ZSByZWNlaXB0IHJlY29yZGVkIGZvciBgdm90ZXJgIG9uIGBwcm9wb3NhbF9pZGAuCgpUaGlzIGlzIGEgcmVhZC1vbmx5IHZpZXc6IGl0IG5ldmVyIHdyaXRlcyBzdG9yYWdlLCBleHRlbmRzIFRUTHMsIG9yCnJlY2FsY3VsYXRlcyB2b3RpbmcgcG93ZXIuIEEgdm90ZXIgdGhhdCBoYXMgbm90IHZvdGVkIHJlY2VpdmVzCmBoYXNfdm90ZWQ6IGZhbHNlYCwgYHN1cHBvcnQ6IE5vbmVgLCBhbmQgYHdlaWdodDogMGAuIEEgbWFsZm9ybWVkCmB2b3RlcmAgYWRkcmVzcyBpcyByZWplY3RlZCBieSB0aGUgU29yb2JhbiBob3N0IGJlZm9yZSB0aGlzIHF1ZXJ5IHJ1bnMKKHRoZSBzaGFyZWQgZXJyb3IgcmVnaXN0cnkgZG9jdW1lbnRzIGJhZCBhZGRyZXNzZXMgYXMgYEludmFsaWRJbnB1dGApLgoKIyBFcnJvcnMKCiogW2BGb3JnZUVycm9yOjpOb3RGb3VuZGBdIOKAlCBubyBwcm9wb3NhbCB3aXRoIHRoaXMgaWQuAAAAAAAQZ2V0X3ZvdGVfcmVjZWlwdAAAAAIAAAAAAAAAC3Byb3Bvc2FsX2lkAAAAAAYAAAAAAAAABXZvdGVyAAAAAAAAEwAAAAEAAAPpAAAH0AAAAAtWb3RlUmVjZWlwdAAAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAALxIb3cgbWFueSB0aW1lcyBgdm90ZXJgIHJldmlzZWQgdGhlaXIgdm90ZSBvbiBgcHJvcG9zYWxfaWRgIHZpYQpbYFNlbGY6OnJldmlzZV92b3RlYF0gKDAgaWYgbmV2ZXIgcmV2aXNlZCBvciBuZXZlciB2b3RlZCkuCgpSZXR1cm5zIFtgRm9yZ2VFcnJvcjo6Tm90Rm91bmRgXSBpZiBgcHJvcG9zYWxfaWRgIGRvZXMgbm90IGV4aXN0LgAAABdnZXRfdm90ZV9yZXZpc2lvbl9jb3VudAAAAAACAAAAAAAAAAtwcm9wb3NhbF9pZAAAAAAGAAAAAAAAAAV2b3RlcgAAAAAAABMAAAABAAAD6QAAAAQAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAXRSZWFkIHRoZSB2b3RlLXBvd2VyIHNuYXBzaG90IGZvciBgdm90ZXJgIG9uIGBwcm9wb3NhbF9pZGAgKHJlYWQtb25seSB2aWV3KS4KCkV4cG9zZXMgdGhlIHNuYXBzaG90IGxlZGdlciBzZXF1ZW5jZSwgdGltZXN0YW1wLCBhbmQgaW1tdXRhYmxlIHJlY29yZGVkCndlaWdodC4gRm9yIGEgbm9uLXZvdGVyIG9uIGFuIGV4aXN0aW5nIHByb3Bvc2FsLCByZXR1cm5zIGBoYXNfdm90ZWQ6IGZhbHNlYCwKYHN1cHBvcnQ6IE5vbmVgLCBgd2VpZ2h0OiAwYCwgYW5kIHRoZSBwcm9wb3NhbCdzIGNyZWF0aW9uIHNuYXBzaG90IGxlZGdlcgphbmQgdGltZXN0YW1wLiBSZXR1cm5zIFtgRm9yZ2VFcnJvcjo6Tm90Rm91bmRgXSBmb3IgYW4gdW5rbm93biBwcm9wb3NhbC4AAAARZ2V0X3ZvdGVfc25hcHNob3QAAAAAAAACAAAAAAAAAAtwcm9wb3NhbF9pZAAAAAAGAAAAAAAAAAV2b3RlcgAAAAAAABMAAAABAAAD6QAAB9AAAAAMVm90ZVNuYXBzaG90AAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAAMtSZWFkIHRoZSByZWNvcmRlZCB2b3Rpbmcgd2VpZ2h0IGZvciBgdm90ZXJgIG9uIGBwcm9wb3NhbF9pZGAgKHJlYWQtb25seSB2aWV3KS4KClJldHVybnMgYE9rKDApYCBmb3IgYW4gYWRkcmVzcyB0aGF0IGhhcyBub3Qgdm90ZWQgb24gdGhlIHByb3Bvc2FsLCBhbmQKW2BGb3JnZUVycm9yOjpOb3RGb3VuZGBdIGZvciBhbiB1bmtub3duIHByb3Bvc2FsIGlkLgAAAAAQZ2V0X3ZvdGVyX3dlaWdodAAAAAIAAAAAAAAAC3Byb3Bvc2FsX2lkAAAAAAYAAAAAAAAABXZvdGVyAAAAAAAAEwAAAAEAAAPpAAAACwAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAPdSZXR1cm4gdGhlIGVmZmVjdGl2ZSB2b3RpbmcgcG93ZXIgb2YgYGFjY291bnRgIChyZWFkLW9ubHkpLgoKRWZmZWN0aXZlIHBvd2VyID0gb3duIGxvY2tlZCBiYWxhbmNlICsgc3VtIG9mIGRlbGVnYXRlZC1pbiB3ZWlnaHQKKHRyYW5zaXRpdmVseSwgdmlhIEJGUyksIG1pbnVzIG93biBiYWxhbmNlIHdoZW4gdGhlIGFjY291bnQgaGFzCmRlbGVnYXRlZCBpdHMgd2VpZ2h0IGF3YXkuIFdhbGxldCBiYWxhbmNlcyBkbyBub3QgY291bnQuAAAAABBnZXRfdm90aW5nX3Bvd2VyAAAAAQAAAAAAAAAHYWNjb3VudAAAAAATAAAAAQAAAAs=",
        "AAAAAAAAAENXZWlnaHQgYGFjY291bnRgIGNvdWxkIGNhc3Qgb24gYHByb3Bvc2FsX2lkYCByaWdodCBub3cgKHJlYWQtb25seSkuAAAAABNnZXRfdm90aW5nX3Bvd2VyX2F0AAAAAAIAAAAAAAAAC3Byb3Bvc2FsX2lkAAAAAAYAAAAAAAAAB2FjY291bnQAAAAAEwAAAAEAAAPpAAAACwAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAADVSZWFkIHRoZSB0aW1lc3RhbXAgd2hlbiB2b3Rpbmcgc3RhcnRzIGZvciBhIHByb3Bvc2FsLgAAAAAAABBnZXRfdm90aW5nX3N0YXJ0AAAAAQAAAAAAAAALcHJvcG9zYWxfaWQAAAAABgAAAAEAAAPpAAAABgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAIVDaGVjayB3aGV0aGVyIGB2b3RlcmAgaGFzIHZvdGVkIG9uIGBwcm9wb3NhbF9pZGAgKHJlYWQtb25seSB2aWV3KS4KClJldHVybnMgW2BGb3JnZUVycm9yOjpOb3RGb3VuZGBdIGlmIGBwcm9wb3NhbF9pZGAgZG9lcyBub3QgZXhpc3QuAAAAAAAACWhhc192b3RlZAAAAAAAAAIAAAAAAAAAC3Byb3Bvc2FsX2lkAAAAAAYAAAAAAAAABXZvdGVyAAAAAAAAEwAAAAEAAAPpAAAAAQAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAACxDb25maWd1cmUgdGhlIGdvdmVybmFuY2UgdG9rZW4gZXhhY3RseSBvbmNlLgAAAAppbml0aWFsaXplAAAAAAABAAAAAAAAABBnb3Zlcm5hbmNlX3Rva2VuAAAAEwAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAAAAAAAHbWlncmF0ZQAAAAABAAAAAAAAAAVhZG1pbgAAAAAAABMAAAABAAAD6QAAAAIAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAAAAAAAPcGVuZGluZ191cGdyYWRlAAAAAAAAAAABAAAD6AAAAAQ=",
        "AAAAAAAAAX9SZXR1cm4gaW5kZXhlZCBwcm9wb3NhbCBpZHMgaW4gZmlyc3Qtdm90ZSBvcmRlciAob2xkZXN0IGZpcnN0KS4KCmBjdXJzb3JgIGlzIGEgemVyby1iYXNlZCBvZmZzZXQ7IGBsaW1pdGAgaXMgY2xhbXBlZCB0bwpbYE1BWF9WT1RFUl9QQUdFX1NJWkVgXS4gQW4gdW5rbm93biB2b3RlciwgemVybyBsaW1pdCBvciBleGhhdXN0ZWQKY3Vyc29yIHJldHVybnMgYW4gZW1wdHkgcGFnZS4gUmV2aXNpb25zIGxlYXZlIHRoZSBpbmRleCB1bmNoYW5nZWQuClRoaXMgcmVhZC1vbmx5IHZpZXcgaW5kZXhlcyBmaXJzdCB2b3RlcyBjYXN0IGFmdGVyIHRoZSBmZWF0dXJlIGlzCmluc3RhbGxlZDsgZWFybGllciB2b3RlcyByZW1haW4gYWNjZXNzaWJsZSB0aHJvdWdoIGBoYXNfdm90ZWRgLgAAAAATcHJvcG9zYWxzX2Zvcl92b3RlcgAAAAADAAAAAAAAAAV2b3RlcgAAAAAAABMAAAAAAAAABmN1cnNvcgAAAAAABAAAAAAAAAAFbGltaXQAAAAAAAAEAAAAAQAAB9AAAAASVm90ZXJQcm9wb3NhbHNQYWdlAAA=",
        "AAAAAAAAAY1DcmVhdGUgYSBuZXcgcHJvcG9zYWwgYW5kIHJldHVybiBpdHMgc3RhYmxlIGlkLgoKUmVxdWlyZXMgYGR1cmF0aW9uID4gMGAgYW5kIGEgY29uZmlndXJlZCBib25kLiBUaGUgcHJvcG9zZXIgaXMKYXV0aG9yaXplZCBhdCBjcmVhdGlvbiB0aW1lLCBhbmQgdGhlaXIgYXV0aG9yaXphdGlvbiBjb3ZlcnMgdGhlCm5lc3RlZCBib25kIHB1bGwuCgpPcmRlcmluZyAobG9hZC1iZWFyaW5nKTogdGhlIGJvbmQgdHJhbnNmZXIgcnVucyAqKmJlZm9yZSoqIHRoZSBpZApjb3VudGVyLCB0aGUgcHJvcG9zYWwgcmVjb3JkLCBhbmQgdGhlIGN1c3RvZHkgdG90YWwgYXJlIHdyaXR0ZW4sIHNvIGEKZmFpbGVkIHRyYW5zZmVyIGxlYXZlcyBubyBwcm9wb3NhbCByZWNvcmQg4oCUIHNlZSB0aGUgbW9kdWxlIGRvY3MuAAAAAAAAB3Byb3Bvc2UAAAAABgAAAAAAAAAIcHJvcG9zZXIAAAATAAAAAAAAAAZ0YXJnZXQAAAAAABMAAAAAAAAABmFjdGlvbgAAAAAADgAAAAAAAAAIZHVyYXRpb24AAAAGAAAAAAAAAAhyZXF1aXJlcwAAA+oAAAAGAAAAAAAAAA5jb25mbGljdHNfd2l0aAAAAAAD6AAAAAYAAAABAAAD6QAAAAYAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAADZDcmVhdGUgYSBwcm9wb3NhbCB3aXRoIGFuIGV4cGxpY2l0IHZvdGluZyBzdGFydCBkZWxheS4AAAAAABJwcm9wb3NlX3dpdGhfZGVsYXkAAAAAAAcAAAAAAAAACHByb3Bvc2VyAAAAEwAAAAAAAAAGdGFyZ2V0AAAAAAATAAAAAAAAAAZhY3Rpb24AAAAAAA4AAAAAAAAABWRlbGF5AAAAAAAABgAAAAAAAAAIZHVyYXRpb24AAAAGAAAAAAAAAAhyZXF1aXJlcwAAA+oAAAAGAAAAAAAAAA5jb25mbGljdHNfd2l0aAAAAAAD6AAAAAYAAAABAAAD6QAAAAYAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAzdSZXZpc2UgYW4gYWxyZWFkeS1jYXN0IHZvdGUgdG8gdGhlIG9wcG9zaXRlIGRpcmVjdGlvbiBiZWZvcmUgdGhlCnZvdGluZyBkZWFkbGluZS4KClRoZSBvcmlnaW5hbCB3ZWlnaHQgKGxvY2tlZCBpbiB0aGUgYFZvdGVSZWNlaXB0YCBhdCBmaXJzdC12b3RlIHRpbWUpCmlzIG1vdmVkIGZyb20gdGhlIG9sZCB0YWxseSBzaWRlIHRvIHRoZSBuZXcgc2lkZSB1c2luZyBjaGVja2VkCmFyaXRobWV0aWMuIFRoZSB0b2tlbiBiYWxhbmNlIGlzICoqbmV2ZXIgcmUtcmVhZCoqOiB0b2tlbiB0cmFuc2ZlcnMKYWZ0ZXIgdGhlIGluaXRpYWwgYHZvdGVgIGNhbGwgZG8gbm90IGFmZmVjdCB2b3RpbmcgcG93ZXIuCgpBbGwgc3RhdGUgY2hhbmdlcyBhcmUgYXRvbWljLiBBIGZhaWxpbmcgY2hlY2tlZC1hcml0aG1ldGljIG9wZXJhdGlvbgpyZXR1cm5zIGFuIGVycm9yIGJlZm9yZSBhbnkgc3RvcmFnZSB3cml0ZSwgc28gYSBmYWlsZWQgcmV2aXNpb24gbGVhdmVzCnRhbGx5IGFuZCByZWNlaXB0IHVuY2hhbmdlZC4KCiMgRXJyb3JzCgoqIFtgRm9yZ2VFcnJvcjo6SW52YWxpZFN0YXRlYF0g4oCUIHByb3Bvc2FsIGlzIG5vdCBgQWN0aXZlYCAoZXhwaXJlZCwKY2FuY2VsbGVkLCBleGVjdXRlZCwgb3IgZGVmZWF0ZWQpLgoqIFtgRm9yZ2VFcnJvcjo6RGVhZGxpbmVSZWFjaGVkYF0g4oCUIHZvdGluZyBkZWFkbGluZSBoYXMgcGFzc2VkLgoqIFtgRm9yZ2VFcnJvcjo6SW52YWxpZElucHV0YF0g4oCUIHZvdGVyIGhhcyBub3QgY2FzdCBhIHZvdGUsIG9yIGBzdXBwb3J0YAppcyB0aGUgc2FtZSBhcyB0aGUgZXhpc3RpbmcgZGlyZWN0aW9uICh1bmNoYW5nZWQgdm90ZSkuAAAAAAtyZXZpc2Vfdm90ZQAAAAADAAAAAAAAAAtwcm9wb3NhbF9pZAAAAAAGAAAAAAAAAAV2b3RlcgAAAAAAABMAAAAAAAAAB3N1cHBvcnQAAAAAAQAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAIpSZXZpc2UgYSBmb3IvYWdhaW5zdCB2b3RlIHRvIGFic3RhaW4uIFRoZSByZWNvcmRlZCB3ZWlnaHQgbW92ZXMgZnJvbQp0aGUgZm9yL2FnYWluc3QgdGFsbHkgaW50byBhYnN0YWluLCB3aGljaCByZW1haW5zIHBhcnRpY2lwYXRpb24tb25seS4AAAAAABNyZXZpc2Vfdm90ZV9hYnN0YWluAAAAAAIAAAAAAAAAC3Byb3Bvc2FsX2lkAAAAAAYAAAAAAAAABXZvdGVyAAAAAAAAEwAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAAAAAAAWcmV2aXNlX3ZvdGVfdG9fYWJzdGFpbgAAAAAAAgAAAAAAAAALcHJvcG9zYWxfaWQAAAAABgAAAAAAAAAFdm90ZXIAAAAAAAATAAAAAQAAA+kAAAACAAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAAAAAAAAac2V0X2V4ZWN1dGlvbl9ncmFjZV9wZXJpb2QAAAAAAAEAAAAAAAAADWdyYWNlX3NlY29uZHMAAAAAAAAGAAAAAQAAA+kAAAACAAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAAG9Qcm9wb3NlIGEgZ292ZXJuYW5jZSBhZGRyZXNzIGNoYW5nZS4gVGhlIHByb3Bvc2VkIGFkZHJlc3MgbXVzdCBhY2NlcHQKYmVmb3JlIGl0IGNhbiB1cGRhdGUgZ292ZXJuYW5jZSBwb2xpY2llcy4AAAAAFnNldF9nb3Zlcm5hbmNlX2FkZHJlc3MAAAAAAAEAAAAAAAAACmdvdmVybmFuY2UAAAAAABMAAAABAAAD6QAAAAIAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAGtDb25maWd1cmUgcXVvcnVtIGJhc2lzIHBvaW50cywgbWluaW11bSBwYXJ0aWNpcGF0aW9uIGFuZCB2b3RpbmcgcGVyaW9kLgoKUmVxdWlyZXMgZ292ZXJuYW5jZSBhdXRob3JpemF0aW9uLgAAAAAVc2V0X2dvdmVybmFuY2VfcG9saWN5AAAAAAAAAwAAAAAAAAAKcXVvcnVtX2JwcwAAAAAABAAAAAAAAAARbWluX3BhcnRpY2lwYXRpb24AAAAAAAALAAAAAAAAAA12b3RpbmdfcGVyaW9kAAAAAAAABgAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAE5TZXQgb3IgY2xlYXIgdGhlIG9wdGlvbmFsIGd1YXJkaWFuIGFkZHJlc3MuIFJlcXVpcmVzIGdvdmVybmFuY2UgYXV0aG9yaXphdGlvbi4AAAAAAAxzZXRfZ3VhcmRpYW4AAAABAAAAAAAAAAhndWFyZGlhbgAAA+gAAAATAAAAAQAAA+kAAAACAAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAAHRDb25maWd1cmUgdGhlIG1heGltdW0gbnVtYmVyIG9mIG9wZW4gcHJvcG9zYWxzIHBlciBwcm9wb3Nlci4KUGFzc2luZyBgTm9uZWAgcmVzdG9yZXMgdGhlIGRlZmF1bHQgdW5saW1pdGVkIGJlaGF2aW9yLgAAABZzZXRfbWF4X29wZW5fcHJvcG9zYWxzAAAAAAABAAAAAAAAAAdtYXhpbXVtAAAAA+gAAAAEAAAAAQAAA+kAAAACAAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAAAAAAAAdc2V0X21pbl9wcm9wb3Nlcl92b3RpbmdfcG93ZXIAAAAAAAABAAAAAAAAAAdtaW5pbXVtAAAAAAsAAAABAAAD6QAAAAIAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAF9Db25maWd1cmUgb3IgY2xlYXIgYW4gb3B0aW9uYWwgc3VwZXJtYWpvcml0eSBhcHByb3ZhbCB0aHJlc2hvbGQgaW4gYmFzaXMgcG9pbnRzICg1MDAwLi49MTAwMDApLgAAAAAbc2V0X3N1cGVybWFqb3JpdHlfdGhyZXNob2xkAAAAAAEAAAAAAAAADXRocmVzaG9sZF9icHMAAAAAAAPoAAAABAAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAAAAAAAPc2V0X3ZvdGVfcmVhc29uAAAAAAMAAAAAAAAAC3Byb3Bvc2FsX2lkAAAAAAYAAAAAAAAABXZvdGVyAAAAAAAAEwAAAAAAAAALcmVhc29uX2hhc2gAAAAD7gAAACAAAAABAAAD6QAAAAIAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAAAAAAAPc3RvcmFnZV92ZXJzaW9uAAAAAAAAAAABAAAABA==",
        "AAAAAAAAALpQZXJtaXNzaW9ubGVzcyBrZWVwZXI6IGJ1bXAgdGhlIHByb3Bvc2FsIGVudHJ5J3MgVFRMIHdpdGhvdXQgY2hhbmdpbmcKYW55IHN0YXRlLiBUaGUgZXhpc3RlbmNlIGNoZWNrIGlzIGRlbGliZXJhdGUg4oCUIHRvdWNoaW5nIGEgbWlzc2luZwppZCBtdXN0IGZhaWwgbG91ZGx5IHdpdGggYEZvcmdlRXJyb3I6Ok5vdEZvdW5kYC4AAAAAAAl0b3VjaF90dGwAAAAAAAABAAAAAAAAAAtwcm9wb3NhbF9pZAAAAAAGAAAAAQAAA+kAAAACAAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAADtSZW1vdmUgYGZyb21gJ3MgYWN0aXZlIGRlbGVnYXRpb24sIHJlc3RvcmluZyBkaXJlY3Qgdm90aW5nLgAAAAAKdW5kZWxlZ2F0ZQAAAAAAAQAAAAAAAAAEZnJvbQAAABMAAAABAAAD6QAAAAIAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAAAAAAAHdXBncmFkZQAAAAADAAAAAAAAAAVhZG1pbgAAAAAAABMAAAAAAAAACXdhc21faGFzaAAAAAAAA+4AAAAgAAAAAAAAAA50YXJnZXRfdmVyc2lvbgAAAAAABAAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAH9WZXRvIGEgc3VjY2VlZGVkLCB1bmV4ZWN1dGVkIHByb3Bvc2FsLiBSZXF1aXJlcyBndWFyZGlhbiBhdXRob3JpemF0aW9uIGFuZApmb3JmZWl0cyBhbnkgcG9zdGVkIGJvbmQgdG8gdGhlIGNvbmZpZ3VyZWQgdHJlYXN1cnkuAAAAAA12ZXRvX3Byb3Bvc2FsAAAAAAAAAQAAAAAAAAALcHJvcG9zYWxfaWQAAAAABgAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAJRDYXN0IGEgdm90ZSBvbiBhbiBhY3RpdmUgcHJvcG9zYWwuCgpSZXF1aXJlcyB0aGUgdm90ZXIuIEVhY2ggdm90ZXIgbWF5IHZvdGUgZXhhY3RseSBvbmNlOyB2b3RpbmcgaXMgY2xvc2VkCm9uY2UgdGhlIGRlYWRsaW5lIChgdm90aW5nX2VuZHNgKSBwYXNzZXMuAAAABHZvdGUAAAADAAAAAAAAAAtwcm9wb3NhbF9pZAAAAAAGAAAAAAAAAAV2b3RlcgAAAAAAABMAAAAAAAAAB3N1cHBvcnQAAAAAAQAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAIhDYXN0IGFuIGFic3RhaW4gdm90ZS4gQWJzdGFpbnMgY291bnQgdG93YXJkIHBhcnRpY2lwYXRpb24gYW5kIHJldGFpbgp0aGUgcmVjb3JkZWQgdm90aW5nIHdlaWdodCwgYnV0IGRvIG5vdCBjaGFuZ2UgZWl0aGVyIG91dGNvbWUgdGFsbHkuAAAADHZvdGVfYWJzdGFpbgAAAAIAAAAAAAAAC3Byb3Bvc2FsX2lkAAAAAAYAAAAAAAAABXZvdGVyAAAAAAAAEwAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAADZSZXR1cm4gYGFtb3VudGAgbG9ja2VkIGdvdmVybmFuY2UgdG9rZW5zIHRvIGBhY2NvdW50YC4AAAAAAA53aXRoZHJhd192b3RlcwAAAAAAAgAAAAAAAAAHYWNjb3VudAAAAAATAAAAAAAAAAZhbW91bnQAAAAAAAsAAAABAAAD6QAAAAsAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAABQAAADRBIGJvbmQgZW50ZXJlZCBjdXN0b2R5IHdpdGggdGhlIHByb3Bvc2FsJ3MgY3JlYXRpb24uAAAAAAAAAApCb25kUG9zdGVkAAAAAAABAAAAC2JvbmRfcG9zdGVkAAAAAAMAAAAAAAAAC3Byb3Bvc2FsX2lkAAAAAAYAAAABAAAAAAAAAAV0b2tlbgAAAAAAABMAAAAAAAAAAAAAAAZhbW91bnQAAAAAAAsAAAAAAAAAAg==",
        "AAAABQAAAINBIGJvbmQgbGVmdCBjdXN0b2R5IG9uIGEgdGVybWluYWwgdHJhbnNpdGlvbjogYmFjayB0byB0aGUgcHJvcG9zZXIKKGBmb3JmZWl0ZWQgPT0gZmFsc2VgKSBvciB0byB0aGUgdHJlYXN1cnkgKGBmb3JmZWl0ZWQgPT0gdHJ1ZWApLgAAAAAAAAAADEJvbmRSZWxlYXNlZAAAAAEAAAANYm9uZF9yZWxlYXNlZAAAAAAAAAUAAAAAAAAAC3Byb3Bvc2FsX2lkAAAAAAYAAAABAAAAAAAAAAV0b2tlbgAAAAAAABMAAAAAAAAAAAAAAAZhbW91bnQAAAAAAAsAAAAAAAAAAAAAAAJ0bwAAAAAAEwAAAAAAAAAAAAAACWZvcmZlaXRlZAAAAAAAAAEAAAAAAAAAAg==",
        "AAAABQAAACZFbWl0dGVkIHdoZW4gYGZyb21gIGRlbGVnYXRlcyB0byBgdG9gLgAAAAAAAAAAAAlEZWxlZ2F0ZWQAAAAAAAABAAAACWRlbGVnYXRlZAAAAAAAAAIAAAAAAAAABGZyb20AAAATAAAAAQAAAAAAAAACdG8AAAAAABMAAAAAAAAAAg==",
        "AAAABQAAAAAAAAAAAAAACUZpbmFsaXNlZAAAAAAAAAEAAAAJZmluYWxpc2VkAAAAAAAABAAAAAAAAAALcHJvcG9zYWxfaWQAAAAABgAAAAEAAAAAAAAABXN0YXRlAAAAAAAH0AAAAA1Qcm9wb3NhbFN0YXRlAAAAAAAAAAAAAAAAAAAJZm9yX3ZvdGVzAAAAAAAACwAAAAAAAAAAAAAADWFnYWluc3Rfdm90ZXMAAAAAAAALAAAAAAAAAAI=",
        "AAAABQAAAAAAAAAAAAAAGEdvdmVybmFuY2VDaGFuZ2VBY2NlcHRlZAAAAAEAAAAaZ292ZXJuYW5jZV9jaGFuZ2VfYWNjZXB0ZWQAAAAAAAIAAAAAAAAACHByZXZpb3VzAAAAEwAAAAEAAAAAAAAAB2N1cnJlbnQAAAAAEwAAAAAAAAAC",
        "AAAABQAAAAAAAAAAAAAAGUdvdmVybmFuY2VDaGFuZ2VDYW5jZWxsZWQAAAAAAAABAAAAG2dvdmVybmFuY2VfY2hhbmdlX2NhbmNlbGxlZAAAAAACAAAAAAAAAAdjdXJyZW50AAAAABMAAAABAAAAAAAAAAljYW5jZWxsZWQAAAAAAAATAAAAAAAAAAI=",
        "AAAABQAAAAAAAAAAAAAAGEdvdmVybmFuY2VDaGFuZ2VQcm9wb3NlZAAAAAEAAAAaZ292ZXJuYW5jZV9jaGFuZ2VfcHJvcG9zZWQAAAAAAAIAAAAAAAAAB2N1cnJlbnQAAAAAEwAAAAEAAAAAAAAACHByb3Bvc2VkAAAAEwAAAAAAAAAC",
        "AAAABQAAAAAAAAAAAAAAD0d1YXJkaWFuVXBkYXRlZAAAAAABAAAAEGd1YXJkaWFuX3VwZGF0ZWQAAAABAAAAAAAAAAhndWFyZGlhbgAAA+gAAAATAAAAAAAAAAI=",
        "AAAABQAAAAAAAAAAAAAADVBvbGljeVVwZGF0ZWQAAAAAAAABAAAADnBvbGljeV91cGRhdGVkAAAAAAADAAAAAAAAAApxdW9ydW1fYnBzAAAAAAAEAAAAAAAAAAAAAAARbWluX3BhcnRpY2lwYXRpb24AAAAAAAALAAAAAAAAAAAAAAANdm90aW5nX3BlcmlvZAAAAAAAAAYAAAAAAAAAAg==",
        "AAAABQAAAAAAAAAAAAAADlByb3Bvc2FsVmV0b2VkAAAAAAABAAAAD3Byb3Bvc2FsX3ZldG9lZAAAAAACAAAAAAAAAAtwcm9wb3NhbF9pZAAAAAAGAAAAAQAAAAAAAAAIZ3VhcmRpYW4AAAATAAAAAAAAAAI=",
        "AAAABQAAAAAAAAAAAAAACFByb3Bvc2VkAAAAAQAAAAhwcm9wb3NlZAAAAAIAAAAAAAAAC3Byb3Bvc2FsX2lkAAAAAAYAAAABAAAAAAAAAARkYXRhAAAH0AAAAAhQcm9wb3NhbAAAAAAAAAAC",
        "AAAABQAAAERFbWl0dGVkIHdoZW4gYSBwcm9wb3NhbCBpcyBjcmVhdGVkIGFuZCBpdHMgc25hcHNob3QgbGVkZ2VyIGlzIGZpeGVkLgAAAAAAAAAQU25hcHNob3RSZWNvcmRlZAAAAAEAAAARc25hcHNob3RfcmVjb3JkZWQAAAAAAAACAAAAAAAAAAtwcm9wb3NhbF9pZAAAAAAGAAAAAQAAAAAAAAAPc25hcHNob3RfbGVkZ2VyAAAAAAQAAAAAAAAAAg==",
        "AAAABQAAAAAAAAAAAAAAHVN1cGVybWFqb3JpdHlUaHJlc2hvbGRVcGRhdGVkAAAAAAAAAQAAAB9zdXBlcm1ham9yaXR5X3RocmVzaG9sZF91cGRhdGVkAAAAAAEAAAAAAAAADXRocmVzaG9sZF9icHMAAAAAAAPoAAAABAAAAAAAAAAC",
        "AAAABQAAADJFbWl0dGVkIHdoZW4gYGZyb21gIHJlbW92ZXMgaXRzIGFjdGl2ZSBkZWxlZ2F0aW9uLgAAAAAAAAAAAAtVbmRlbGVnYXRlZAAAAAABAAAAC3VuZGVsZWdhdGVkAAAAAAEAAAAAAAAABGZyb20AAAATAAAAAQAAAAI=",
        "AAAABQAAAIlBIHZvdGVyIGFic3RhaW5lZCwgZWl0aGVyIGFzIGEgZmlyc3Qgdm90ZSBvciBieSByZXZpc2luZyBvbmUuIEtlcHQKYXBhcnQgZnJvbSBgVm90ZUNhc3RgLCB3aG9zZSBgc3VwcG9ydGAgZmxhZyBjYW5ub3QgZXhwcmVzcyBhYnN0YWluaW5nLgAAAAAAAAAAAAANVm90ZUFic3RhaW5lZAAAAAAAAAEAAAAOdm90ZV9hYnN0YWluZWQAAAAAAAMAAAAAAAAAC3Byb3Bvc2FsX2lkAAAAAAYAAAABAAAAAAAAAAV2b3RlcgAAAAAAABMAAAABAAAAAAAAAAZ3ZWlnaHQAAAAAAAsAAAAAAAAAAg==",
        "AAAABQAAAAAAAAAAAAAACFZvdGVDYXN0AAAAAQAAAAl2b3RlX2Nhc3QAAAAAAAAEAAAAAAAAAAtwcm9wb3NhbF9pZAAAAAAGAAAAAQAAAAAAAAAFdm90ZXIAAAAAAAATAAAAAAAAAAAAAAAHc3VwcG9ydAAAAAABAAAAAAAAAAAAAAAGd2VpZ2h0AAAAAAALAAAAAAAAAAI=",
        "AAAABQAAAAAAAAAAAAAAClZvdGVSZWFzb24AAAAAAAEAAAALdm90ZV9yZWFzb24AAAAAAwAAAAAAAAALcHJvcG9zYWxfaWQAAAAABgAAAAEAAAAAAAAABXZvdGVyAAAAAAAAEwAAAAEAAAAAAAAAC3JlYXNvbl9oYXNoAAAAA+4AAAAgAAAAAAAAAAI=",
        "AAAABQAAAHlBIHZvdGVyIHJldmlzZWQgdGhlIGRpcmVjdGlvbiBvZiBhbiBhbHJlYWR5LWNhc3Qgdm90ZSB3aGlsZSB0aGUKcHJvcG9zYWwgd2FzIHN0aWxsIGFjdGl2ZSBhbmQgd2l0aGluIHRoZSB2b3RpbmcgZGVhZGxpbmUuAAAAAAAAAAAAAAtWb3RlUmV2aXNlZAAAAAABAAAADHZvdGVfcmV2aXNlZAAAAAQAAAAAAAAAC3Byb3Bvc2FsX2lkAAAAAAYAAAABAAAAAAAAAAV2b3RlcgAAAAAAABMAAAAAAAAAAAAAAAtuZXdfc3VwcG9ydAAAAAABAAAAAAAAAAAAAAAGd2VpZ2h0AAAAAAALAAAAAAAAAAI=",
        "AAAABQAAAEBFbWl0dGVkIHdoZW4gYGFjY291bnRgIGxvY2tzIGdvdmVybmFuY2UgdG9rZW5zIGFzIHZvdGluZyB3ZWlnaHQuAAAAAAAAAA5Wb3Rlc0RlcG9zaXRlZAAAAAAAAQAAAA92b3Rlc19kZXBvc2l0ZWQAAAAAAwAAAAAAAAAHYWNjb3VudAAAAAATAAAAAQAAAAAAAAAGYW1vdW50AAAAAAALAAAAAAAAAAAAAAAHYmFsYW5jZQAAAAALAAAAAAAAAAI=",
        "AAAABQAAADtFbWl0dGVkIHdoZW4gYGFjY291bnRgIHRha2VzIGxvY2tlZCBnb3Zlcm5hbmNlIHRva2VucyBiYWNrLgAAAAAAAAAADlZvdGVzV2l0aGRyYXduAAAAAAABAAAAD3ZvdGVzX3dpdGhkcmF3bgAAAAADAAAAAAAAAAdhY2NvdW50AAAAABMAAAABAAAAAAAAAAZhbW91bnQAAAAAAAsAAAAAAAAAAAAAAAdiYWxhbmNlAAAAAAsAAAAAAAAAAg==",
        "AAAABAAAAZxTaGFyZWQgZXJyb3IgdHlwZSB1c2VkIGFjcm9zcyBhbGwgU29yb2JhbiBGb3JnZSBjb250cmFjdHMuCgpEZWZpbmluZyBhIHNpbmdsZSBlcnJvciBlbnVtIGluIGBzaGFyZWQtdXRpbHNgIGtlZXBzIHRoZSBvbi1jaGFpbiBlcnJvcgpzcGFjZSBjb25zaXN0ZW50IGFuZCBpbnRlbGxpZ2libGUgdG8gU0RLIGNvbnN1bWVycywgYW5kIGF2b2lkcyBldmVyeQpjb250cmFjdCByZS1kZWNsYXJpbmcgdGhlIHNhbWUgZmFpbHVyZSBtb2Rlcy4gQ29udHJhY3QgY3JhdGVzIG1heSBleHBvc2UKdGhlaXIgb3duIGRvbWFpbi1zcGVjaWZpYyBlcnJvcnMsIGJ1dCBzaG91bGQgcHJlZmVyIHRoZXNlIHdoZXJlIHRoZXkgZml0LgoKRXJyb3IgY29kZXMgc3RhcnQgYXQgMTsgY29kZSAwIGlzIHJlc2VydmVkIGJ5IHRoZSBTb3JvYmFuIGhvc3QuAAAAAAAAAApGb3JnZUVycm9yAAAAAAAWAAAAM1RoZSBjYWxsZXIgaXMgbm90IHBlcm1pdHRlZCB0byBwZXJmb3JtIHRoaXMgYWN0aW9uLgAAAAAMVW5hdXRob3JpemVkAAAAAQAAAEpUaGUgcmVxdWVzdGVkIGVudGl0eSAoZXNjcm93LCBwcm9wb3NhbCwgc3Vic2NyaXB0aW9uLCAuLi4pIGRvZXMgbm90IGV4aXN0LgAAAAAACE5vdEZvdW5kAAAAAgAAAEhPbmUgb3IgbW9yZSBhcmd1bWVudHMgZmFpbGVkIHZhbGlkYXRpb24gKGUuZy4gemVybyBhbW91bnQsIGJhZCBhZGRyZXNzKS4AAAAMSW52YWxpZElucHV0AAAAAwAAAENUaGUgY29udHJhY3QgZG9lcyBub3QgaG9sZCBlbm91Z2ggYmFsYW5jZSB0byBzYXRpc2Z5IHRoZSBvcGVyYXRpb24uAAAAABFJbnN1ZmZpY2llbnRGdW5kcwAAAAAAAAQAAABCVGhlIGVudGl0eSB3YXMgYWxyZWFkeSBpbml0aWFsaXNlZDsgcmUtaW5pdGlhbGlzYXRpb24gaXMgcmVqZWN0ZWQuAAAAAAASQWxyZWFkeUluaXRpYWxpemVkAAAAAAAFAAAANlRoZSBlbnRpdHkgd2FzIGV4cGVjdGVkIHRvIGJlIGluaXRpYWxpc2VkIGJ1dCB3YXMgbm90LgAAAAAADk5vdEluaXRpYWxpemVkAAAAAAAGAAAANkFuIG9wZXJhdGlvbiB3YXMgYXR0ZW1wdGVkIGFmdGVyIGl0cyBkZWFkbGluZSBlbGFwc2VkLgAAAAAAD0RlYWRsaW5lUmVhY2hlZAAAAAAHAAAAQUEgcmVxdWlyZWQgdG9rZW4gYWxsb3dhbmNlIHdhcyBsb3dlciB0aGFuIHRoZSBhbW91bnQgYmVpbmcgc3BlbnQuAAAAAAAAFUluc3VmZmljaWVudEFsbG93YW5jZQAAAAAAAAgAAAAjQW4gYXJpdGhtZXRpYyBvcGVyYXRpb24gb3ZlcmZsb3dlZC4AAAAAEkFyaXRobWV0aWNPdmVyZmxvdwAAAAAACQAAAEJDb250cmFjdC1zcGVjaWZpYyBlcnJvciB0aGF0IGRvZXMgbm90IG1hcCB0byB0aGUgY2F0ZWdvcmllcyBhYm92ZS4AAAAAAAZDdXN0b20AAAAAAAoAAAFsQSBTRVAtNDEgdG9rZW4gaW52b2NhdGlvbiBmYWlsZWQgKGluc3VmZmljaWVudCBiYWxhbmNlLCBtaXNzaW5nIG9yCmRlYXV0aG9yaXplZCB0cnVzdGxpbmUsIHVuZGVwbG95ZWQgdG9rZW4gY29udHJhY3QsIG9yIHRva2VuLWxvZ2ljCnJlamVjdGlvbikuIFRoZSByYXcgdG9rZW4gZXJyb3IgZGlzY3JpbWluYW50IGlzIGludGVudGlvbmFsbHkgbm90CmZvcndhcmRlZCDigJQgY2FsbGVycyBjYW5ub3QgdGVsbCB3aGljaCBjb250cmFjdCBwcm9kdWNlZCBhIGZvcndhcmRlZApjb2RlLCBzbyBpdCBpcyBidWNrZXRlZDsgdGhlIHJvb3QgY2F1c2UgcmVtYWlucyB2aXNpYmxlIGluIHRoZQp0cmFuc2FjdGlvbidzIGRpYWdub3N0aWMgZXZlbnRzLgAAABNUb2tlblRyYW5zZmVyRmFpbGVkAAAAAAsAAADbQSBjcm9zcy1jb250cmFjdCBpbnZvY2F0aW9uIGZhaWxlZCAodGFyZ2V0IHJldmVydGVkIG9yIGhvc3QKYWJvcnQpLiBUaGUgdGFyZ2V0IHJldmVydHMgYXJlIHN1cmZhY2VkIGhlcmUgc28gdGhlIGNhbGxlciBjYW4KZGlzdGluZ3Vpc2ggdGhlbSBmcm9tIHRva2VuLXRyYW5zZmVyIGZhaWx1cmVzLCBhbmQgdGhlIGludm9raW5nCnRyYW5zYWN0aW9uIGlzIGxlZnQgdW4tZXhlY3V0ZWQuAAAAABhDb250cmFjdEludm9jYXRpb25GYWlsZWQAAAAMAAABDFRoZSByZXF1ZXN0ZWQgd2l0aGRyYXdhbCB3b3VsZCBwdXNoIGEgdG9rZW4ncyByb2xsaW5nLXdpbmRvdyB0b3RhbApwYXN0IGl0cyBjb25maWd1cmVkIHdpdGhkcmF3YWwgbGltaXQuIEtlcHQgZGlzdGluY3QgZnJvbQpbYEZvcmdlRXJyb3I6OkludmFsaWRJbnB1dGBdIHNvIGEgY2FsbGVyIGNhbiB0ZWxsIGEgcG9saWN5IHJlamVjdGlvbgooYSB2YWxpZCB3aXRoZHJhd2FsIHRoYXQgaXMgdG9vIGxhcmdlIHJpZ2h0IG5vdykgZnJvbSBhIG1hbGZvcm1lZAphcmd1bWVudC4AAAAXV2l0aGRyYXdhbExpbWl0RXhjZWVkZWQAAAAADQAAARtBIHN1YnNjcmlwdGlvbiBpcyBpbiB0aGUgYFBhc3REdWVgIGxhcHNlZCBzdGF0ZSBhbmQgdGhlIHJlcXVlc3RlZApvcGVyYXRpb24gY2Fubm90IGJlIHBlcmZvcm1lZCB1bnRpbCBhIGNhdGNoLXVwIGNoYXJnZSByZXN0b3JlcyBpdCB0bwpgQWN0aXZlYC4gS2VwdCBkaXN0aW5jdCBmcm9tIFtgRm9yZ2VFcnJvcjo6RGVhZGxpbmVSZWFjaGVkYF0gc28gYSBjYWxsZXIKY2FuIHRlbGwgYSBsYXBzZWQgYmlsbGluZyBzdGF0ZSBmcm9tIGFuIGFyZ3VtZW50IHRoYXQgd2FzIG1lcmVseQp0b28gZWFybHkuAAAAABNTdWJzY3JpcHRpb25QYXN0RHVlAAAAAA4AAABxQSBwcm9wb3NlciBoYXMgcmVhY2hlZCB0aGUgbWF4aW11bSBhbGxvd2VkIGNvbmN1cnJlbnQgYWN0aXZlIHByb3Bvc2FscwpvciBpcyB3aXRoaW4gdGhlIHByb3Bvc2VyIGNvb2xkb3duIHdpbmRvdy4AAAAAAAAQUHJvcG9zZXJDb29sZG93bgAAAA8AAAEvQSBzZWxsZXIncyByZWxlYXNlIHJlcXVlc3QgaXMgd2FpdGluZyBvdXQgaXRzIHJldmlldyB3aW5kb3csIHNvIHRoZQpidXllciBjYW5ub3QgdGFrZSB0aGUgZnVuZHMgYmFjayBieSByZWZ1bmRpbmcuIFRoZSBidXllciBjYW4gYXBwcm92ZQp0aGUgcmVsZWFzZSBvciByYWlzZSBhIGRpc3B1dGUgaW5zdGVhZC4gS2VwdCBkaXN0aW5jdCBmcm9tCltgRm9yZ2VFcnJvcjo6SW52YWxpZElucHV0YF0gc28gYSB3YWxsZXQgY2FuIGV4cGxhaW4gd2h5IHRoZSByZWZ1bmQKd2FzIHJlZnVzZWQgYW5kIG9mZmVyIHRoZSBkaXNwdXRlIHBhdGguAAAAAA5SZWxlYXNlUGVuZGluZwAAAAAAEAAAADlUaGUgY3VycmVudCBsaWZlY3ljbGUgc3RhdGUgZG9lcyBub3QgYWxsb3cgdGhlIG9wZXJhdGlvbi4AAAAAAAAMSW52YWxpZFN0YXRlAAAAEQAAAK5BIHRyYW5jaGUgaW5kZXggcGFzc2VkIHRvIGEgcGVyLXRyYW5jaGUgdmVzdGluZyBvcGVyYXRpb24gaXMgb3V0c2lkZQp0aGUgc2NoZWR1bGUncyB0cmFuY2hlIHRhYmxlOyBpbnNwZWN0IHRoZSByZWNvcmRlZCB0cmFuY2hlIGNvdW50IGFuZApyZXRyeSB3aXRoIGEgdmFsaWQgemVyby1iYXNlZCBpbmRleC4AAAAAABZUcmFuY2hlSW5kZXhPdXRPZlJhbmdlAAAAAAASAAAAvlRoZSBzZWxlY3RlZCBhcmJpdGVyIGlzIG5vdCBpbiB0aGUgZXh0ZXJuYWwgYXJiaXRlciByZWdpc3RyeSAobmV2ZXIKcmVnaXN0ZXJlZCwgb3Igc2luY2UgcmVtb3ZlZCkuIEtlcHQgZGlzdGluY3QgZnJvbQpbYEZvcmdlRXJyb3I6Ok5vdEZvdW5kYF0gc28gYSB3YWxsZXQgY2FuIHByb21wdCBmb3IgYSBkaWZmZXJlbnQgYXJiaXRlci4AAAAAABRBcmJpdGVyTm90UmVnaXN0ZXJlZAAAABMAAABAVGhlIGFyYml0ZXIgaXMgYWxyZWFkeSBwcmVzZW50IGluIHRoZSBleHRlcm5hbCBhcmJpdGVyIHJlZ2lzdHJ5LgAAABhBcmJpdGVyQWxyZWFkeVJlZ2lzdGVyZWQAAAAUAAAATEEgcHJvcG9zZXIgZG9lcyBub3QgaGF2ZSBlbm91Z2ggZWZmZWN0aXZlIHZvdGluZyBwb3dlciB0byBjcmVhdGUgYSBwcm9wb3NhbC4AAAAZSW5zdWZmaWNpZW50UHJvcG9zZXJQb3dlcgAAAAAAABUAAABJQSBzdWNjZWVkZWQgcHJvcG9zYWwgd2FzIG5vdCBleGVjdXRlZCB3aXRoaW4gaXRzIGNvbmZpZ3VyZWQgZ3JhY2UgcGVyaW9kLgAAAAAAAA9Qcm9wb3NhbEV4cGlyZWQAAAAAFg==" ]),
      options
    )
  }
  public readonly fromJSON = {
    vote: this.txFromJSON<Result<void>>,
        execute: this.txFromJSON<Result<void>>,
        migrate: this.txFromJSON<Result<void>>,
        propose: this.txFromJSON<Result<u64>>,
        upgrade: this.txFromJSON<Result<void>>,
        delegate: this.txFromJSON<Result<void>>,
        has_voted: this.txFromJSON<Result<boolean>>,
        touch_ttl: this.txFromJSON<Result<void>>,
        initialize: this.txFromJSON<Result<void>>,
        undelegate: this.txFromJSON<Result<void>>,
        get_deposit: this.txFromJSON<i128>,
        revise_vote: this.txFromJSON<Result<void>>,
        abstain_vote: this.txFromJSON<Result<void>>,
        get_delegate: this.txFromJSON<Option<string>>,
        get_guardian: this.txFromJSON<Option<string>>,
        get_proposal: this.txFromJSON<Result<Proposal>>,
        set_guardian: this.txFromJSON<Result<void>>,
        vote_abstain: this.txFromJSON<Result<void>>,
        deposit_votes: this.txFromJSON<Result<i128>>,
        get_proposals: this.txFromJSON<Result<Array<Proposal>>>,
        veto_proposal: this.txFromJSON<Result<void>>,
        cancel_upgrade: this.txFromJSON<Result<void>>,
        configure_bond: this.txFromJSON<Result<void>>,
        withdraw_votes: this.txFromJSON<Result<i128>>,
        cancel_proposal: this.txFromJSON<Result<void>>,
        expire_proposal: this.txFromJSON<Result<void>>,
        get_bond_config: this.txFromJSON<Result<BondConfig>>,
        get_vote_reason: this.txFromJSON<Option<Buffer>>,
        pending_upgrade: this.txFromJSON<Option<u32>>,
        set_vote_reason: this.txFromJSON<Result<void>>,
        storage_version: this.txFromJSON<u32>,
        get_dependencies: this.txFromJSON<Result<DependencyView>>,
        get_vote_receipt: this.txFromJSON<Result<VoteReceipt>>,
        get_voter_weight: this.txFromJSON<Result<i128>>,
        get_voting_power: this.txFromJSON<i128>,
        get_voting_start: this.txFromJSON<Result<u64>>,
        get_abstain_votes: this.txFromJSON<Result<i128>>,
        get_vote_snapshot: this.txFromJSON<Result<VoteSnapshot>>,
        get_config_summary: this.txFromJSON<GovernanceConfigSummary>,
        get_proposal_count: this.txFromJSON<u64>,
        get_total_deposits: this.txFromJSON<i128>,
        propose_with_delay: this.txFromJSON<Result<u64>>,
        get_proposal_policy: this.txFromJSON<Result<GovernancePolicy>>,
        get_proposal_status: this.txFromJSON<Result<ProposalStatus>>,
        get_proposals_batch: this.txFromJSON<Result<Array<ProposalLookupResult>>>,
        get_voting_power_at: this.txFromJSON<Result<i128>>,
        proposals_for_voter: this.txFromJSON<VoterProposalsPage>,
        revise_vote_abstain: this.txFromJSON<Result<void>>,
        get_snapshot_balance: this.txFromJSON<Result<i128>>,
        get_governance_policy: this.txFromJSON<Result<GovernancePolicy>>,
        get_proposal_snapshot: this.txFromJSON<Result<ProposalSnapshot>>,
        set_governance_policy: this.txFromJSON<Result<void>>,
        get_max_open_proposals: this.txFromJSON<Option<u32>>,
        revise_vote_to_abstain: this.txFromJSON<Result<void>>,
        set_governance_address: this.txFromJSON<Result<void>>,
        set_max_open_proposals: this.txFromJSON<Result<void>>,
        get_vote_revision_count: this.txFromJSON<Result<u32>>,
        accept_governance_address: this.txFromJSON<Result<void>>,
        get_active_proposal_count: this.txFromJSON<u32>,
        get_proposals_by_proposer: this.txFromJSON<Result<ProposalIdsPage>>,
        get_execution_grace_period: this.txFromJSON<u64>,
        get_proposal_ids_by_status: this.txFromJSON<Result<Array<u64>>>,
        set_execution_grace_period: this.txFromJSON<Result<void>>,
        get_supermajority_threshold: this.txFromJSON<Result<Option<u32>>>,
        set_supermajority_threshold: this.txFromJSON<Result<void>>,
        get_min_proposer_voting_power: this.txFromJSON<i128>,
        set_min_proposer_voting_power: this.txFromJSON<Result<void>>,
        get_pending_governance_address: this.txFromJSON<Option<string>>,
        cancel_governance_address_change: this.txFromJSON<Result<void>>
  }
}