#![no_std]
#![allow(clippy::too_many_arguments)]

//! # Soroban Forge — DAO Governance contract
//!
//! A minimal on-chain governance primitive: members create proposals, cast one
//! vote each (`for`/`against`, tallied in governance-token units), and a
//! proposal is finalised once voting ends — passing when it has a strict
//! majority of `for` votes.
//!
//! Lifecycle:
//!
//! ```text
//! propose (voting_ends = now + duration)
//!   --> Active --vote × n--> voting ends
//!   --> execute: for > against ? Succeeded : Defeated
//!   --> execute (on Succeeded): target.execute(action) --> Executed (terminal)
//!   --> cancel (proposer only): Cancelled (terminal)
//! ```
//!
//! When voting ends, calling `execute` finalises the vote tally:
//! - If `for_votes > against_votes`, the proposal becomes `Succeeded`.
//! - Otherwise, the proposal becomes `Defeated`.
//!
//! Once a proposal is `Succeeded`, calling `execute` performs a real
//! cross-contract call (`target.execute(action)`) using `env.try_invoke_contract`.
//! - If the target invocation succeeds, the proposal transitions to `Executed`.
//! - If the target invocation reverts, `ForgeError::ContractInvocationFailed` is
//!   returned and the proposal remains in the `Succeeded` state (not `Executed`),
//!   leaving target state unchanged and allowing execution to be re-attempted.
//!
//! `Defeated`, `Executed`, `Cancelled`, and still-`Active` proposals cannot be
//! executed; a second `execute` on an `Executed` proposal is rejected.
//!
//! ## Proposal dependencies
//!
//! `propose` may store `requires` edges (all must reach `Executed`) and one
//! `conflicts_with` edge (execution blocks this proposal). The first execute
//! after voting can still finalise a passed proposal to `Succeeded`; later
//! dispatch is checked before any target invocation or bond movement. Missing
//! requirements return `DeadlineReached`, executed conflicts return
//! `InvalidInput`, and cancelled/defeated requirements return
//! `ContractInvocationFailed`. A dependent stranded by cancellation remains
//! `Succeeded` with its bond held; there is no automatic cancellation.
//!
//! Proposal-time cycle detection is iterative DFS over `requires` edges. It
//! uses an explicit Soroban `Vec` stack and a visited set, with O(V + E)
//! work over the reachable subgraph and no recursion depth growth. Dependency
//! records are stored on each persistent proposal; no top-level storage key
//! is added. A future `Queued` timelock composes after dependencies resolve,
//! but neither queueing nor time-based gating is implemented here.
//!
//! ## Proposal bonds (token custody)
//!
//! Proposals are not free. Once the bond is configured (see
//! [`DaoGovernance::configure_bond`]), every `propose` pulls `amount` of the
//! configured SEP-41 `token` from the proposer into this contract's custody
//! *before* any state is written. The bond is released exactly once, on the
//! proposal's terminal transition:
//!
//! ```text
//! configure_bond (one-time): token + amount + treasury
//! propose      --transfer--> proposer -> contract   (BondPosted)
//! execute      (Succeeded -> Executed) -> refund    contract -> proposer
//! cancel       (Active -> Cancelled)   -> refund    contract -> proposer
//! execute      (Active -> Defeated)    -> forfeit   contract -> treasury
//! ```
//!
//! - **Refunded** to the proposer: `Executed` (the proposal passed and was
//!   dispatched) and `Cancelled` (the proposer withdrew it).
//! - **Forfeited** to the configured treasury: `Defeated` (the vote failed).
//!
//! Design decisions (both answered in favour of "no new privileged role"):
//! - *Where does a forfeited bond go?* To a **treasury address fixed at
//!   configuration time**. An arbitrary SEP-41 token cannot be burned, and
//!   parking forfeits inside the contract forever would need a privileged
//!   sweep entrypoint (and would keep the contract non-empty after every
//!   proposal is terminal).
//! - *Who sets the bond?* A **one-time, permissionless `configure_bond`**,
//!   mirroring the multi-sig wallet's `initialize`: the deployer calls it in
//!   the deploy transaction and the configuration is immutable afterwards, so
//!   no admin key exists. Per-proposal self-serve bond amounts were rejected:
//!   a proposer who picks their own amount defeats the anti-spam purpose.
//!
//! An unconfigured contract rejects `propose` with
//! [`ForgeError::NotInitialized`] — bond-less proposals are never accepted,
//! so a deployment that forgets to configure is unusable rather than
//! spam-prone.
//!
//! ## Ordering discipline (load-bearing)
//!
//! Every path that moves bonds follows `crates/escrow/src/lib.rs`: the token
//! transfer runs **first**, state is written **after** it succeeds. A failing
//! transfer reverts the whole invocation with storage untouched — including,
//! on `Executed`, the target dispatch — so there is no state/ledger
//! divergence window. Token failures are bucketed into
//! [`ForgeError::TokenTransferFailed`], never forwarded.
//!
//! Double release is structurally impossible: the bond moves in the same
//! frame as the one and only terminal state transition of the proposal, and
//! every terminal transition is state-gated. A failed release surfaces its
//! error with the proposal still in its pre-transition state (retryable).
//!
//! Authorization model:
//! - `configure_bond` is permissionless and callable exactly once.
//! - `propose` requires the proposer; their signature covers the nested
//!   bond pull.
//! - `vote` requires the voter and is one-vote-per-voter per proposal.
//! - `execute` may be called by anyone (permissionless), but only once voting
//!   has ended — including on paths that pay out or forfeit a bond; contract
//!   self-authorization covers the outgoing transfer.
//! - `cancel_proposal` requires the original proposer and freezes a
//!   not-yet-executed proposal; the refund runs in that same call.
//! - `get_proposal`, `get_proposal_status`, and `get_bond_config` are read-only
//!   views.
//!
//! The `Queued` state is reserved for an optional timelock that lands in a
//! follow-up; it is not reachable through the current public interface.
//! `initialize` configures the SEP-41 governance token once. Proposal bonds
//! are separate custody and never enter the vote tally.
//!
//! Snapshot voting and delegation:
//! - Holders lock governance tokens with `deposit_votes`; locked tokens are the
//!   only source of voting weight. SEP-41 transfers do not notify this
//!   contract, so wallet balances cannot be tracked safely: the same tokens
//!   could be recorded for two accounts and counted twice.
//! - Every deposit and withdrawal checkpoints the account's locked balance. A
//!   proposal records its creation ledger and a vote is weighted by the latest
//!   checkpoint taken **strictly before** that ledger, so later deposits,
//!   withdrawals and transfers never change it.
//! - Deposits share the contract's token balance with proposal bonds but are
//!   accounted separately (`get_total_deposits` and the bond custody total).
//! - `delegate` / `undelegate` move snapshot weight between accounts. Each
//!   account's weight is consumed at most once per proposal, whether it is
//!   cast directly or through a delegate.

#[cfg(test)]
extern crate std;

use soroban_forge_shared_utils::{bump_entry as shared_bump_entry, ForgeError};
use soroban_sdk::{
    contract, contractclient, contractevent, contractimpl, contracttype, token, Address, Bytes,
    BytesN, Env, IntoVal, Map, Symbol, Val,
};

/// Public interface for the Soroban Forge DAO governance contract.
mod migrations;

#[contractclient(name = "SorobanForgeDaoGovernanceClient")]
pub trait SorobanForgeDaoGovernance {
    /// Replace this contract's WASM and record `target_version` as pending.
    ///
    /// No migration runs here: the new code runs its own through `migrate`.
    fn upgrade(
        env: Env,
        admin: Address,
        wasm_hash: soroban_sdk::BytesN<32>,
        target_version: u32,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;
    /// Run the migrations compiled into the current code up to the pending
    /// target version, then clear it. A failed step rolls the call back.
    fn migrate(env: Env, admin: Address) -> Result<(), soroban_forge_shared_utils::ForgeError>;
    /// Abandon the pending migration, keeping the current code and storage.
    ///
    /// The WASM is not reverted; call `upgrade` with the old hash for that.
    fn cancel_upgrade(
        env: Env,
        admin: Address,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;
    /// Return the target version of an upgrade that has not been migrated yet.
    fn pending_upgrade(env: Env) -> Option<u32>;
    /// Return the current storage schema version (zero before setup).
    fn storage_version(env: Env) -> u32;

    /// Configure the SEP-41 governance token for weighted voting.
    ///
    /// Permissionless and one-time; the first caller fixes the token.
    ///
    /// # Errors
    ///
    /// * [`ForgeError::AlreadyInitialized`] — governance token is already set.
    fn initialize(
        env: Env,
        governance_token: Address,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Configure the proposal bond for the first and only time.
    ///
    /// Records the SEP-41 `token` every `propose` must post, the `amount` of
    /// that token pulled per proposal, and the `treasury` address that
    /// receives bonds forfeited by defeated proposals.
    ///
    /// Permissionless by design, mirroring the multi-sig wallet's
    /// `initialize`: the deployer calls it in the deploy transaction, and
    /// after that the configuration is immutable. No admin role exists —
    /// there is nothing privileged left to call.
    ///
    /// # Errors
    ///
    /// * [`ForgeError::AlreadyInitialized`] — a bond configuration already
    ///   exists.
    /// * [`ForgeError::InvalidInput`] — `amount <= 0` (a zero bond would
    ///   make `propose` free).
    fn configure_bond(
        env: Env,
        token: Address,
        amount: i128,
        treasury: Address,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Read the bond configuration (read-only view).
    ///
    /// # Errors
    ///
    /// * [`ForgeError::NotInitialized`] — no bond has been configured, in
    ///   which case `propose` is rejected too.
    fn get_bond_config(env: Env) -> Result<BondConfig, soroban_forge_shared_utils::ForgeError>;

    /// Create a new proposal with a target contract and encoded action payload.
    ///
    /// `duration` (seconds) defines how long voting stays open. Returns the
    /// stable proposal id.
    ///
    /// Posting the bond is part of creation: `amount` of the configured
    /// token is transferred from the proposer into this contract *before*
    /// any state is written, so a failed transfer leaves no proposal record.
    ///
    /// # Errors
    ///
    /// * [`ForgeError::InvalidInput`] — `duration == 0`.
    /// * [`ForgeError::NotInitialized`] — no bond configuration; free
    ///   proposals are never accepted.
    /// * [`ForgeError::TokenTransferFailed`] — the bond pull failed
    ///   (insufficient proposer balance, deauthorized token, undeployed
    ///   token contract); no proposal, no counter increment.
    /// * [`ForgeError::ArithmeticOverflow`] — the id counter or the
    ///   running bond-custody total would overflow.
    /// * [`ForgeError::NotFound`] — a dependency id does not exist.
    /// * [`ForgeError::InvalidInput`] — a self edge, duplicate edge, consumed
    ///   proposal reference, or dependency cycle is supplied.
    fn propose(
        env: Env,
        proposer: Address,
        target: Address,
        action: Bytes,
        duration: u64,
        requires: soroban_sdk::Vec<u64>,
        conflicts_with: Option<u64>,
    ) -> Result<u64, soroban_forge_shared_utils::ForgeError>;

    /// Read the execution-order and conflict edges for a proposal.
    fn get_dependencies(
        env: Env,
        proposal_id: u64,
    ) -> Result<DependencyView, soroban_forge_shared_utils::ForgeError>;

    /// Cast `voter`'s balance-weighted vote (for/against) on `proposal_id`.
    /// The SEP-41 balance is read at vote time; zero balance is rejected.
    /// One vote per voter regardless of balance.
    ///
    /// # Errors
    ///
    /// * [`ForgeError::NotInitialized`] — governance token has not been set.
    /// * [`ForgeError::InvalidInput`] — proposal inactive, duplicate vote, or
    ///   voter has zero governance-token balance.
    /// * [`ForgeError::DeadlineReached`] — voting has closed.
    /// * [`ForgeError::ArithmeticOverflow`] — adding the weight overflows.
    fn vote(
        env: Env,
        proposal_id: u64,
        voter: Address,
        support: bool,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Revise an already-cast vote to the opposite direction before the
    /// voting deadline.
    ///
    /// The original weight (locked at first-vote time) is moved from the old
    /// tally side to the new one using checked arithmetic. The token balance
    /// is never re-read, so token transfers after the initial vote do not
    /// affect voting power.
    ///
    /// # Errors
    ///
    /// * [`ForgeError::Unauthorized`] — `voter.require_auth()` fails.
    /// * [`ForgeError::InvalidState`] — the proposal is not `Active`
    ///   (expired, cancelled, executed, or defeated).
    /// * [`ForgeError::DeadlineReached`] — voting has closed.
    /// * [`ForgeError::InvalidInput`] — `voter` has not cast a vote yet, or
    ///   `support` is the same direction as the existing vote.
    fn revise_vote(
        env: Env,
        proposal_id: u64,
        voter: Address,
        support: bool,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Finalise a proposal once voting has ended, and execute passed proposals.
    ///
    /// Also the bond-release path: a proposal that becomes `Defeated`
    /// forfeits its bond to the configured treasury, and one that reaches
    /// `Executed` refunds the bond to the proposer — both inside this call,
    /// before the terminal state is written.
    ///
    /// # Errors
    ///
    /// * [`ForgeError::NotFound`] — no proposal with this id.
    /// * [`ForgeError::InvalidInput`] — voting has not ended, or the
    ///   proposal is already terminal.
    /// * [`ForgeError::ContractInvocationFailed`] — the target reverted;
    ///   the proposal stays `Succeeded` and the bond stays in custody.
    /// * [`ForgeError::DeadlineReached`] — a required proposal has not yet
    ///   executed; the succeeded proposal and bond remain unchanged.
    /// * [`ForgeError::InvalidInput`] — the conflicting proposal executed.
    /// * [`ForgeError::ContractInvocationFailed`] — a required proposal was
    ///   cancelled or defeated, permanently blocking this proposal.
    /// * [`ForgeError::TokenTransferFailed`] — the bond refund/forfeit
    ///   transfer failed; the proposal state is untouched (still retryable).
    fn execute(env: Env, proposal_id: u64) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Withdraw a proposal that has not yet been executed.
    ///
    /// Only the original proposer may cancel. Once cancelled the proposal is
    /// frozen against further votes and cannot be executed. The bond is
    /// refunded to the proposer in the same call, before the state write.
    ///
    /// * [`ForgeError::NotFound`] — no proposal with this id.
    /// * [`ForgeError::Unauthorized`] — `proposer` is not the original proposer.
    /// * [`ForgeError::InvalidInput`] — the proposal is no longer `Active`.
    /// * [`ForgeError::TokenTransferFailed`] — the bond refund failed; the
    ///   proposal stays `Active` and the bond stays in custody.
    fn cancel_proposal(
        env: Env,
        proposal_id: u64,
        proposer: Address,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Read a stored proposal by id (read-only view).
    fn get_proposal(
        env: Env,
        proposal_id: u64,
    ) -> Result<Proposal, soroban_forge_shared_utils::ForgeError>;

    /// Look up up to [`MAX_BATCH_PROPOSAL_LOOKUP`] proposals by ID in the order given.
    /// Missing IDs return [`ProposalLookupResult::Missing`] instead of failing the batch.
    fn get_proposals_batch(
        env: Env,
        proposal_ids: soroban_sdk::Vec<u64>,
    ) -> Result<soroban_sdk::Vec<ProposalLookupResult>, soroban_forge_shared_utils::ForgeError>;

    /// Read a read-only proposal status summary (read-only view).
    fn get_proposal_status(
        env: Env,
        proposal_id: u64,
    ) -> Result<ProposalStatus, soroban_forge_shared_utils::ForgeError>;

    /// Return the total number of proposals created (read-only view).
    fn get_proposal_count(env: Env) -> u64;

    /// Read a paginated slice of proposals ordered by proposal ID (read-only view).
    fn get_proposals(
        env: Env,
        offset: u32,
        limit: u32,
    ) -> Result<soroban_sdk::Vec<Proposal>, soroban_forge_shared_utils::ForgeError>;

    /// Read the ids of proposals whose current status matches `state` (read-only view).
    ///
    /// Examines at most `limit` consecutive proposal ids after `offset` and
    /// returns those whose [`ProposalStatus::state`], as reported by
    /// `get_proposal_status`, equals `state`.
    fn get_proposal_ids_by_status(
        env: Env,
        state: ProposalState,
        offset: u32,
        limit: u32,
    ) -> Result<soroban_sdk::Vec<u64>, soroban_forge_shared_utils::ForgeError>;
    /// Read a bounded page of proposal ids in first-vote order (oldest first).
    fn proposals_for_voter(env: Env, voter: Address, cursor: u32, limit: u32)
        -> VoterProposalsPage;

    /// Read a page of proposal IDs created by `proposer`.
    ///
    /// `cursor` is a zero-based offset into the proposer's proposal history.
    fn get_proposals_by_proposer(
        env: Env,
        proposer: Address,
        cursor: u64,
        limit: u32,
    ) -> Result<ProposalIdsPage, soroban_forge_shared_utils::ForgeError>;

    /// Check whether a voter has already cast a vote on a proposal (read-only view).
    fn has_voted(
        env: Env,
        proposal_id: u64,
        voter: Address,
    ) -> Result<bool, soroban_forge_shared_utils::ForgeError>;

    /// Read the exact vote direction and recorded weight for a voter.
    ///
    /// Returns [`ForgeError::NotFound`] for an unknown proposal. A well-formed
    /// address that has not voted yields a no-vote receipt.
    fn get_vote_receipt(
        env: Env,
        proposal_id: u64,
        voter: Address,
    ) -> Result<VoteReceipt, soroban_forge_shared_utils::ForgeError>;

    /// How many times `voter` revised their vote on `proposal_id` via
    /// `revise_vote` (0 if never revised or never voted).
    ///
    /// # Errors
    ///
    /// * [`ForgeError::NotFound`] — `proposal_id` does not exist.
    fn get_vote_revision_count(
        env: Env,
        proposal_id: u64,
        voter: Address,
    ) -> Result<u32, soroban_forge_shared_utils::ForgeError>;

    /// Read the proposal-level snapshot metadata (snapshot ledger sequence and
    /// ledger timestamp recorded when the proposal was created).
    ///
    /// # Errors
    ///
    /// * [`ForgeError::NotFound`] — no proposal with this id.
    fn get_proposal_snapshot(
        env: Env,
        proposal_id: u64,
    ) -> Result<ProposalSnapshot, soroban_forge_shared_utils::ForgeError>;

    /// Set or clear the optional guardian address. Requires governance authorization.
    fn set_guardian(
        env: Env,
        guardian: Option<Address>,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Return the currently configured guardian address, if any.
    fn get_guardian(env: Env) -> Option<Address>;

    /// Veto a succeeded, unexecuted proposal. Requires guardian authorization and
    /// forfeits any posted bond to the configured treasury.
    fn veto_proposal(
        env: Env,
        proposal_id: u64,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Read the vote-power snapshot for `voter` on `proposal_id`, including
    /// the snapshot ledger sequence, timestamp, and recorded voter weight.
    ///
    /// Returns zero weight (`has_voted: false`, `weight: 0`) for an address
    /// that has not voted on the proposal, and [`ForgeError::NotFound`] for an
    /// unknown proposal id.
    fn get_vote_snapshot(
        env: Env,
        proposal_id: u64,
        voter: Address,
    ) -> Result<VoteSnapshot, soroban_forge_shared_utils::ForgeError>;

    /// Read the recorded voting weight for `voter` on `proposal_id`.
    ///
    /// Returns `Ok(0)` when `voter` has not voted on `proposal_id`, and
    /// [`ForgeError::NotFound`] for an unknown proposal id.
    fn get_voter_weight(
        env: Env,
        proposal_id: u64,
        voter: Address,
    ) -> Result<i128, soroban_forge_shared_utils::ForgeError>;

    /// Permissionless keeper entrypoint: extend the persistent storage TTL of a proposal.
    ///
    /// # Errors
    ///
    /// * [`ForgeError::NotFound`] — no proposal with this id.
    fn touch_ttl(env: Env, proposal_id: u64) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Read how many active proposals `proposer` currently has in flight (read-only view).
    fn get_active_proposal_count(env: Env, proposer: Address) -> u32;

    /// Delegate `from`'s voting weight to `to`.
    ///
    /// Requires `from.require_auth()`. Self-delegation and cycles are rejected.
    /// Chains longer than [`MAX_DELEGATION_DEPTH`] hops are also rejected.
    /// An account that has delegated its weight cannot vote directly; its
    /// effective weight is added to the delegate's tally instead.
    ///
    /// # Errors
    ///
    /// * [`ForgeError::InvalidInput`] — `from == to`, cycle detected, or chain too long.
    fn delegate(
        env: Env,
        from: Address,
        to: Address,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Remove `from`'s active delegation, restoring direct voting.
    ///
    /// Requires `from.require_auth()`. A no-op if `from` has no delegation.
    fn undelegate(env: Env, from: Address) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Return the address `account` has delegated to, or `None`.
    fn get_delegate(env: Env, account: Address) -> Option<Address>;

    /// Return the effective voting power of `account`: own balance plus all
    /// weight transitively delegated to `account`, minus anything `account`
    /// has itself delegated away.
    fn get_voting_power(env: Env, account: Address) -> i128;

    /// Lock `amount` governance tokens from `account` as voting weight.
    ///
    /// Requires `account`'s authorization. Returns the new locked balance,
    /// which counts on proposals created in a later ledger.
    fn deposit_votes(
        env: Env,
        account: Address,
        amount: i128,
    ) -> Result<i128, soroban_forge_shared_utils::ForgeError>;

    /// Return `amount` locked governance tokens to `account`.
    ///
    /// Requires `account`'s authorization. Allowed at any time; weight on
    /// proposals that already exist is unaffected. Returns the new balance.
    fn withdraw_votes(
        env: Env,
        account: Address,
        amount: i128,
    ) -> Result<i128, soroban_forge_shared_utils::ForgeError>;

    /// Governance tokens `account` currently has locked.
    fn get_deposit(env: Env, account: Address) -> i128;

    /// Governance tokens locked by all accounts, excluding proposal bonds.
    fn get_total_deposits(env: Env) -> i128;

    /// Balance `account` carries on `proposal_id`: its locked balance
    /// at the last checkpoint before the proposal was created.
    fn get_snapshot_balance(
        env: Env,
        proposal_id: u64,
        account: Address,
    ) -> Result<i128, soroban_forge_shared_utils::ForgeError>;

    /// Weight `account` could cast on `proposal_id` right now: snapshot
    /// balance plus unspent snapshot weight delegated to it. Zero if
    /// `account` has delegated away or already spent its weight.
    fn get_voting_power_at(
        env: Env,
        proposal_id: u64,
        account: Address,
    ) -> Result<i128, soroban_forge_shared_utils::ForgeError>;
    /// Configure quorum basis points, minimum participation and voting period.
    ///
    /// Requires governance authorization.
    fn set_governance_policy(
        env: Env,
        quorum_bps: u32,
        min_participation: i128,
        voting_period: u64,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Read the currently configured governance policy.
    fn get_governance_policy(
        env: Env,
    ) -> Result<GovernancePolicy, soroban_forge_shared_utils::ForgeError>;

    /// Return a read-only summary of token, governance address, policy, and bond config.
    fn get_config_summary(env: Env) -> GovernanceConfigSummary;

    /// Read the snapshotted governance policy for a proposal.
    fn get_proposal_policy(
        env: Env,
        proposal_id: u64,
    ) -> Result<GovernancePolicy, soroban_forge_shared_utils::ForgeError>;

    /// Propose a governance address change. The new address must accept it
    /// before it can update governance policies.
    fn set_governance_address(
        env: Env,
        governance: Address,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Set the maximum number of open proposals allowed per proposer.
    /// `None` removes the limit. Requires governance authorization.
    fn set_max_open_proposals(
        env: Env,
        maximum: Option<u32>,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Read the configured per-proposer maximum; `None` means unlimited.
    fn get_max_open_proposals(env: Env) -> Option<u32>;

    /// Accept a proposed governance address change.
    fn accept_governance_address(
        env: Env,
        governance: Address,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Cancel a pending governance address change using current governance authorization.
    fn cancel_governance_address_change(
        env: Env,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Read the currently proposed governance address, if any.
    fn get_pending_governance_address(env: Env) -> Option<Address>;

    /// Create a proposal with a delayed voting start.
    fn propose_with_delay(
        env: Env,
        proposer: Address,
        target: Address,
        action: Bytes,
        delay: u64,
        duration: u64,
        requires: soroban_sdk::Vec<u64>,
        conflicts_with: Option<u64>,
    ) -> Result<u64, soroban_forge_shared_utils::ForgeError>;

    /// Read the timestamp when voting starts for a proposal.
    fn get_voting_start(
        env: Env,
        proposal_id: u64,
    ) -> Result<u64, soroban_forge_shared_utils::ForgeError>;

    /// Configure or clear an optional supermajority approval threshold in basis points (5000..=10000).
    ///
    /// Requires governance authorization. `None` restores simple majority approval.
    fn set_supermajority_threshold(
        env: Env,
        threshold_bps: Option<u32>,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Read the currently configured supermajority threshold in basis points, if set.
    fn get_supermajority_threshold(
        env: Env,
    ) -> Result<Option<u32>, soroban_forge_shared_utils::ForgeError>;

    /// Cast an abstain vote that contributes to participation without affecting
    /// the for/against outcome.
    fn vote_abstain(
        env: Env,
        proposal_id: u64,
        voter: Address,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    fn abstain_vote(
        env: Env,
        proposal_id: u64,
        voter: Address,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Change an abstain vote to a for or against vote.
    fn revise_vote_abstain(
        env: Env,
        proposal_id: u64,
        voter: Address,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    fn revise_vote_to_abstain(
        env: Env,
        proposal_id: u64,
        voter: Address,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Read the total abstain weight for a proposal.
    fn get_abstain_votes(
        env: Env,
        proposal_id: u64,
    ) -> Result<i128, soroban_forge_shared_utils::ForgeError>;

    /// Set the minimum effective voting power required to create proposals.
    fn set_min_proposer_voting_power(
        env: Env,
        minimum: i128,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Read the minimum effective voting power required to create proposals.
    fn get_min_proposer_voting_power(env: Env) -> i128;

    /// Store or replace a 32-byte rationale hash for a cast vote.
    fn set_vote_reason(
        env: Env,
        proposal_id: u64,
        voter: Address,
        reason_hash: BytesN<32>,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Read the optional rationale hash for a cast vote.
    fn get_vote_reason(env: Env, proposal_id: u64, voter: Address) -> Option<BytesN<32>>;

    /// Set the execution grace period in seconds. Zero means unlimited.
    fn set_execution_grace_period(
        env: Env,
        grace_seconds: u64,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Read the active execution grace period in seconds.
    fn get_execution_grace_period(env: Env) -> u64;

    /// Settle a succeeded proposal whose execution grace period has passed.
    ///
    /// Permissionless: marks it `Expired` and forfeits its bond to the
    /// treasury. `execute` only rejects an expired proposal, because an error
    /// cannot commit state.
    ///
    /// # Errors
    ///
    /// * [`ForgeError::NotFound`] — no proposal with this id.
    /// * [`ForgeError::InvalidInput`] — the proposal is not `Succeeded`, or
    ///   its grace period is unlimited or has not passed.
    fn expire_proposal(
        env: Env,
        proposal_id: u64,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;
}

/// Authenticated governance policy controlling proposal lifecycle rules.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GovernancePolicy {
    /// Quorum required for proposal approval in basis points (0..=10_000).
    pub quorum_bps: u32,
    /// Minimum total votes cast (for + against) required for finalization.
    pub min_participation: i128,
    /// Default or enforced voting window length in seconds.
    pub voting_period: u64,
}

/// Immutable receipt for a single proposal vote.
///
/// `support` and `weight` are the values recorded at vote time. They are never
/// recalculated from the voter's current token balance.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VoteReceipt {
    /// Whether this voter cast a vote on the proposal.
    pub has_voted: bool,
    /// Recorded direction: `Some(true)` for, `Some(false)` against.
    /// `None` means no vote was recorded. Abstain is not supported by `vote`.
    pub support: Option<bool>,
    /// Governance-token balance recorded when the vote was cast.
    pub weight: i128,
}

/// Maximum delegation chain depth. A chain `A → B → C → … → Z` of this many
/// hops is accepted; a chain that would require one more hop is rejected with
/// [`ForgeError::InvalidInput`].
///
/// Kept deliberately small (8) so that `get_voting_power` and `vote` both
/// traverse chains in bounded time without deep recursion.
pub const MAX_DELEGATION_DEPTH: u32 = 8;

/// Maximum number of deposit checkpoints retained per account. When full the
/// oldest checkpoint is dropped, so proposals created more than this many
/// distinct checkpoint-ledgers ago may lose their snapshot for that account.
pub const MAX_CHECKPOINTS: u32 = 16;

/// Maximum number of proposal IDs accepted in a single batch lookup call.
pub const MAX_BATCH_PROPOSAL_LOOKUP: u32 = 50;

/// Typed per-item result returned by [`DaoGovernance::get_proposals_batch`].
#[allow(clippy::large_enum_variant)]
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProposalLookupResult {
    /// Proposal found for the requested ID.
    Found(Proposal),
    /// No proposal exists for the requested ID.
    Missing(u64),
}
/// Snapshot ledger sequence and timestamp recorded for a proposal.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProposalSnapshot {
    /// Proposal identifier.
    pub proposal_id: u64,
    /// Ledger sequence number at which the proposal was created.
    pub snapshot_ledger: u32,
    /// Ledger timestamp at which the proposal was created.
    pub snapshot_timestamp: u64,
}

/// Read-only vote-power snapshot for a voter on a proposal.
///
/// Exposes the snapshot ledger and timestamp alongside the immutable weight
/// recorded when the vote was cast (or `0` when the address has not voted).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VoteSnapshot {
    /// Proposal identifier.
    pub proposal_id: u64,
    /// Whether this voter cast a vote on the proposal.
    pub has_voted: bool,
    /// Recorded vote direction (`Some(true)` for, `Some(false)` against, `None` if not voted).
    pub support: Option<bool>,
    /// Recorded voting weight (`0` for non-voters).
    pub weight: i128,
    /// Ledger sequence when the snapshot was recorded.
    pub snapshot_ledger: u32,
    /// Ledger timestamp when the snapshot was recorded.
    pub snapshot_timestamp: u64,
}

/// Lifecycle state of a governance proposal.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProposalState {
    /// Open for voting.
    Active,
    /// Approved and ready for execution.
    Succeeded,
    /// Rejected or expired.
    Defeated,
    /// Successfully executed on-chain (terminal).
    Executed,
    /// Queued for delayed execution (optional timelock).
    Queued,
    /// Withdrawn by the proposer before execution; terminal and immutable.
    Cancelled,
    /// Vetoed by the guardian after succeeding and before execution; terminal.
    Vetoed,
    /// A succeeded proposal was not executed within its grace period.
    Expired,
}

/// Lifecycle state of the bond posted for a proposal.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BondState {
    /// Held by this contract since `propose`; the only state a live
    /// proposal can be in.
    Posted,
    /// Returned to the proposer when the proposal reached `Executed` or
    /// `Cancelled` (terminal).
    Refunded,
    /// Sent to the configured treasury when the proposal was `Defeated`
    /// (terminal).
    Forfeited,
}

/// The one-time proposal-bond configuration.
///
/// Written once by [`DaoGovernance::configure_bond`] and immutable
/// afterwards; read by `propose` (what to pull) and by the terminal
/// transitions (where a forfeit goes).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BondConfig {
    /// SEP-41 token every proposal must post as a bond.
    pub token: Address,
    /// Amount of `token` pulled from the proposer on `propose`.
    pub amount: i128,
    /// Receives bonds forfeited by defeated proposals. Never receives
    /// refunds and holds no other authority.
    pub treasury: Address,
}

/// Read-only snapshot of DAO voting token, governance authority, policy, and bond config.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GovernanceConfigSummary {
    /// Configured governance token address, if initialized.
    pub governance_token: Option<Address>,
    /// Configured governance address, if set.
    pub governance: Option<Address>,
    /// Active governance policy (defaults to zeroed fields when unset).
    pub policy: GovernancePolicy,
    /// Whether proposal bond configuration has been set.
    pub bond_configured: bool,
    /// Configured bond token address, if configured.
    pub bond_token: Option<Address>,
    /// Configured bond amount (0 when unconfigured).
    pub bond_amount: i128,
    /// Configured bond treasury address, if configured.
    pub bond_treasury: Option<Address>,
}

/// A single governance proposal.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Proposal {
    /// Stable identifier assigned at creation.
    pub proposal_id: u64,
    /// Address that created the proposal.
    pub proposer: Address,
    /// Target contract to invoke on successful execution.
    pub target: Address,
    /// Encoded action to execute on success.
    pub action: Bytes,
    /// Tally of "for" votes (in governance-token units).
    pub for_votes: i128,
    /// Tally of "against" votes (in governance-token units).
    pub against_votes: i128,
    /// Ledger timestamp at which voting closes.
    pub voting_ends: u64,
    /// Current state.
    pub state: ProposalState,
    /// SEP-41 token this proposal's bond was posted in (the configured
    /// token at creation time).
    pub bond_token: Address,
    /// Bond amount posted at creation; the exact figure refunded or
    /// forfeited on the terminal transition.
    pub bond_amount: i128,
    /// Lifecycle of this proposal's bond. Moves in the same frame as the
    /// terminal proposal state, exactly once.
    pub bond_state: BondState,
    /// Proposals that must execute before this one.
    pub requires: soroban_sdk::Vec<u64>,
    /// Proposal whose execution blocks this one.
    pub conflicts_with: Option<u64>,
}

/// A bounded page of proposal IDs created by one proposer.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProposalIdsPage {
    /// Proposal IDs in creation order.
    pub proposal_ids: soroban_sdk::Vec<u64>,
    /// Offset to pass as the next cursor, or `None` when the page is final.
    pub next_cursor: Option<u64>,
}

/// Dependency edges exposed to indexers independently of the full proposal.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DependencyView {
    /// Proposals that must execute first.
    pub requires: soroban_sdk::Vec<u64>,
    /// Proposal whose execution blocks this proposal.
    pub conflicts_with: Option<u64>,
}

/// A read-only summary of a proposal's readiness state.
///
/// Returned by [`SorobanForgeDaoGovernance::get_proposal_status`].
/// Distinguishes executable, retryable, expired, rejected, and terminal
/// states where applicable.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProposalStatus {
    /// Tally of "against" votes in governance-token units.
    pub against_votes: i128,
    /// Tally of "for" votes in governance-token units.
    pub for_votes: i128,
    /// Whether the proposal can be executed now (i.e. `Succeeded` with
    /// dependencies met and voting deadline passed).
    pub is_executable: bool,
    /// Whether the proposal is in a retryable state (e.g. `Succeeded` whose
    /// target invocation previously failed; bond still in custody).
    pub is_retryable: bool,
    /// Unique proposal identifier.
    pub proposal_id: u64,
    /// Current lifecycle state of the proposal.
    pub state: ProposalState,
    /// Ledger timestamp at which voting closes (0 if proposal is not `Active`).
    pub voting_ends: u64,
}

// Per-voter, per-proposal and per-proposer records live in their own persistent
// entries. Instance storage is one entry with a size cap that every call loads,
// so keeping them there would eventually block all voting. Records written by
// older versions are still read from the instance until they are replaced.

fn vote_data_get<V: soroban_sdk::TryFromVal<Env, soroban_sdk::Val>>(
    env: &Env,
    key: &DataKey,
) -> Option<V> {
    env.storage()
        .persistent()
        .get(key)
        .or_else(|| env.storage().instance().get(key))
}

fn vote_data_has(env: &Env, key: &DataKey) -> bool {
    env.storage().persistent().has(key) || env.storage().instance().has(key)
}

fn vote_data_set<V: soroban_sdk::IntoVal<Env, soroban_sdk::Val>>(
    env: &Env,
    key: &DataKey,
    value: &V,
) {
    env.storage().persistent().set(key, value);
    bump_entry(env, key);
    // Drop the old copy, which also shrinks the instance entry over time.
    if env.storage().instance().has(key) {
        env.storage().instance().remove(key);
    }
}

/// Append `proposal_id` to the voter's history. Called once per proposal, on
/// the first vote of any kind; revisions keep the original position.
fn index_voter_proposal(env: &Env, voter: &Address, proposal_id: u64) {
    let key = DataKey::VoterProposals(voter.clone());
    let mut history: soroban_sdk::Vec<u64> = env
        .storage()
        .persistent()
        .get(&key)
        .unwrap_or_else(|| soroban_sdk::Vec::new(env));
    history.push_back(proposal_id);
    env.storage().persistent().set(&key, &history);
    bump_entry(env, &key);
}

/// Bump a persistent entry's TTL to the workspace policy's 30-day horizon
/// when it falls inside its one-day threshold — see
/// `soroban_forge_shared_utils::ttl`.
///
/// Thin wrapper over [`soroban_forge_shared_utils::bump_entry`] — the
/// canonical helper (issue #127); the policy lives there.
fn bump_entry(env: &Env, key: &DataKey) {
    shared_bump_entry(env, key);
}

/// Extend the contract instance's TTL to the same 30-day horizon as the
/// proposal entries. Vote receipts, vote snapshots, proposal snapshots and the
/// id counter live in instance storage, so without this they could expire
/// during a long voting period even though the proposal itself is bumped.
fn bump_instance(env: &Env) {
    env.storage().instance().extend_ttl(
        soroban_forge_shared_utils::BUMP_THRESHOLD,
        soroban_forge_shared_utils::BUMP_AMOUNT,
    );
}

/// Instance and persistent storage keys.
#[contracttype]
enum DataKey {
    /// The proposal record for `u64` id (persistent storage).
    Proposal(u64),
    /// Marks that `voter` has already voted on `proposal_id`.
    Vote(u64, Address),
    /// Monotonic proposal id counter.
    Count,
    /// The immutable [`BondConfig`]; present only once configured.
    Bond,
    /// Running total of bonds currently in custody (`i128`). Starts at 0,
    /// grows by `bond_amount` on every `propose`, shrinks on every refund
    /// or forfeit. Together with `TotalDeposits` (when the bond token is also
    /// the governance token) it must always equal this contract's balance.
    BondHeld,
    /// Immutable SEP-41 governance token used to weight votes (instance storage).
    GovernanceToken,
    /// Number of `Active` proposals (not yet finalized or cancelled) for a proposer.
    ActiveProposalCount(Address),
    /// Exact direction and weight recorded for a voter's receipt.
    ///
    /// Appended last so existing `DataKey` discriminants stay unchanged for
    /// contracts upgraded from a version without receipts.
    VoteReceipt(u64, Address),
    /// The delegate `from` has currently assigned their voting weight to.
    /// Absent when `from` has no active delegation.
    Delegate(Address),
    /// Set of addresses that have delegated (directly) to `to`.
    /// Stored as a `Vec<Address>` in persistent storage.
    Delegators(Address),
    /// Active governance policy controlling newly created proposals.
    GovernancePolicy,
    /// Snapshot of the governance policy at creation time for proposal `u64`.
    ProposalPolicy(u64),
    /// Explicit governance address override authorized to update governance policies.
    Governance,
    /// Ledger timestamp when voting starts for proposal `u64`.
    VotingStart(u64),
    /// Voting delay in seconds configured at proposal creation.
    VotingDelay(u64),
    /// Number of times `voter` revised their vote on proposal `u64` via `revise_vote`.
    VoteRevisions(u64, Address),
    /// Total weight of abstain votes for proposal `u64`.
    AbstainVotes(u64),
    /// Optional 32-byte rationale hash for a cast vote.
    VoteReason(u64, Address),
    /// Minimum effective voting power required to create a proposal.
    MinProposerVotingPower,
    /// Execution grace period in seconds. Zero means unlimited.
    ExecutionGracePeriod,
    /// Ledger timestamp at which proposal `u64` became Succeeded.
    SucceededAt(u64),
    /// Execution grace period snapshotted for proposal `u64`.
    ProposalExecutionGrace(u64),
    /// Ledger sequence and timestamp recorded when `proposal_id` was created.
    ProposalSnapshot(u64),
    /// Ledger sequence and timestamp recorded when `voter` cast a vote on `proposal_id`.
    VoteSnapshot(u64, Address),
    /// Optional guardian address authorized to veto succeeded, unexecuted proposals.
    Guardian,
    /// Append-only per-voter history (persistent storage).
    VoterProposals(Address),
    /// Optional supermajority approval threshold in basis points (5000..=10000).
    SupermajorityBps,
    /// Snapshotted supermajority approval threshold in basis points for proposal `u64`.
    ProposalSupermajorityBps(u64),
    /// Number of proposals created by an address.
    ProposerProposalCount(Address),
    /// Proposal ID at a zero-based position in one address's proposal index.
    ProposerProposal(Address, u64),
    /// Governance address awaiting acceptance by the proposed address.
    PendingGovernance,
    /// Governance-set maximum open proposals per proposer; absent means unlimited.
    /// Appended to preserve existing encoded key discriminants.
    MaxOpenProposals,
    /// Ascending `(ledger_sequence, locked balance)` checkpoints for an account.
    /// The last entry is the account's current deposit.
    Checkpoints(Address),
    /// Marks that an account's snapshot weight has been consumed on a proposal,
    /// either by its own vote or by a delegate's vote.
    PowerUsed(u64, Address),
    /// Governance tokens locked by all accounts (`i128`), excluding bonds.
    TotalDeposits,
}

/// Maximum number of ids returned by `proposals_for_voter` in one call.
pub const MAX_VOTER_PAGE_SIZE: u32 = 100;

/// A page of proposals on which a voter has cast a vote.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VoterProposalsPage {
    /// Proposal ids in first-vote order (oldest first).
    pub ids: soroban_sdk::Vec<u64>,
    /// Total indexed proposals for this voter.
    pub total: u32,
    /// Offset for the next page, or `None` at the end of the history.
    pub next_cursor: Option<u32>,
}

/// Maximum proposal IDs returned by one proposer-index query.
pub const MAX_PROPOSALS_BY_PROPOSER_PAGE_SIZE: u32 = 50;

/// The deployable DAO governance contract.
#[contract]
pub struct DaoGovernance;

#[contractimpl]
impl DaoGovernance {
    pub fn __constructor(env: Env, admin: Address) {
        soroban_forge_shared_utils::initialize_upgrade_admin(&env, &admin).unwrap();
    }

    pub fn migrate(env: Env, admin: Address) -> Result<(), ForgeError> {
        soroban_forge_shared_utils::migrate_contract(&env, &admin, migrations::migrate)
    }

    pub fn upgrade(
        env: Env,
        admin: Address,
        wasm_hash: soroban_sdk::BytesN<32>,
        target_version: u32,
    ) -> Result<(), ForgeError> {
        soroban_forge_shared_utils::upgrade_contract(&env, &admin, &wasm_hash, target_version)
    }

    pub fn cancel_upgrade(env: Env, admin: Address) -> Result<(), ForgeError> {
        soroban_forge_shared_utils::cancel_pending_upgrade(&env, &admin)
    }

    pub fn storage_version(env: Env) -> u32 {
        soroban_forge_shared_utils::storage_version(&env)
    }

    pub fn pending_upgrade(env: Env) -> Option<u32> {
        soroban_forge_shared_utils::pending_target_version(&env)
    }

    /// Configure the governance token exactly once.
    pub fn initialize(env: Env, governance_token: Address) -> Result<(), ForgeError> {
        let storage = env.storage().instance();
        if storage.has(&DataKey::GovernanceToken) {
            return Err(ForgeError::AlreadyInitialized);
        }
        storage.set(&DataKey::GovernanceToken, &governance_token);
        Ok(())
    }

    /// Configure the proposal bond for the first and only time.
    ///
    /// Permissionless one-shot (see [`SorobanForgeDaoGovernance::configure_bond`]):
    /// the deployer calls it in the deploy transaction and the configuration
    /// never changes afterwards, so no privileged role exists.
    pub fn configure_bond(
        env: Env,
        token: Address,
        amount: i128,
        treasury: Address,
    ) -> Result<(), ForgeError> {
        // One-shot check first: a second call is a programming error even if
        // its arguments are also invalid.
        if env.storage().instance().has(&DataKey::Bond) {
            return Err(ForgeError::AlreadyInitialized);
        }
        // A zero or negative bond would make `propose` free (or pay the
        // proposer) — the exact spam vector this feature exists to close.
        if amount <= 0 {
            return Err(ForgeError::InvalidInput);
        }
        env.storage().instance().set(
            &DataKey::Bond,
            &BondConfig {
                token,
                amount,
                treasury,
            },
        );
        env.storage().instance().set(&DataKey::BondHeld, &0i128);
        Ok(())
    }

    /// Read the bond configuration (read-only view).
    ///
    /// Returns `ForgeError::NotInitialized` while the contract has no bond
    /// configuration — the same precondition `propose` enforces.
    pub fn get_bond_config(env: Env) -> Result<BondConfig, ForgeError> {
        Self::bond_config_impl(&env)
    }

    /// Create a new proposal and return its stable id.
    ///
    /// Requires `duration > 0` and a configured bond. The proposer is
    /// authorized at creation time, and their authorization covers the
    /// nested bond pull.
    ///
    /// Ordering (load-bearing): the bond transfer runs **before** the id
    /// counter, the proposal record, and the custody total are written, so a
    /// failed transfer leaves no proposal record — see the module docs.
    pub fn propose(
        env: Env,
        proposer: Address,
        target: Address,
        action: Bytes,
        duration: u64,
        requires: soroban_sdk::Vec<u64>,
        conflicts_with: Option<u64>,
    ) -> Result<u64, ForgeError> {
        Self::propose_with_delay(
            env,
            proposer,
            target,
            action,
            0,
            duration,
            requires,
            conflicts_with,
        )
    }

    /// Create a proposal with an explicit voting start delay.
    pub fn propose_with_delay(
        env: Env,
        proposer: Address,
        target: Address,
        action: Bytes,
        delay: u64,
        duration: u64,
        requires: soroban_sdk::Vec<u64>,
        conflicts_with: Option<u64>,
    ) -> Result<u64, ForgeError> {
        let active_policy = env
            .storage()
            .instance()
            .get(&DataKey::GovernancePolicy)
            .unwrap_or(GovernancePolicy {
                quorum_bps: 0,
                min_participation: 0,
                voting_period: duration,
            });
        let effective_duration = if duration > 0 {
            duration
        } else if active_policy.voting_period > 0 {
            active_policy.voting_period
        } else {
            return Err(ForgeError::InvalidInput);
        };
        if effective_duration == 0 {
            return Err(ForgeError::InvalidInput);
        }
        proposer.require_auth();
        let minimum: i128 = env
            .storage()
            .instance()
            .get(&DataKey::MinProposerVotingPower)
            .unwrap_or(0);
        if minimum > 0 {
            Self::governance_token_impl(&env)?;
            let proposer_power = Self::voting_power_impl(&env, &proposer);
            if proposer_power < minimum {
                return Err(ForgeError::InsufficientProposerPower);
            }
        }
        let open_count = Self::active_proposal_count(&env, &proposer);
        if let Some(maximum) = env
            .storage()
            .instance()
            .get::<_, u32>(&DataKey::MaxOpenProposals)
        {
            if open_count >= maximum {
                return Err(ForgeError::ProposerCooldown);
            }
        }
        let bond = Self::bond_config_impl(&env)?;

        // Pure validation first: id, deadline, and custody arithmetic are
        // all checked before a single token moves or a single key is
        // written. `BondHeld` overflow is the i128 boundary guard on the
        // running custody total.
        let count: u64 = env.storage().instance().get(&DataKey::Count).unwrap_or(0);
        let proposal_id = count.checked_add(1).ok_or(ForgeError::ArithmeticOverflow)?;
        Self::validate_dependencies(&env, proposal_id, &requires, conflicts_with)?;
        let voting_start = env
            .ledger()
            .timestamp()
            .checked_add(delay)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        let voting_ends = voting_start
            .checked_add(effective_duration)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        let held = Self::bond_held(&env);
        let next_held = held
            .checked_add(bond.amount)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        let proposer_count_key = DataKey::ProposerProposalCount(proposer.clone());
        let proposer_index: u64 = env
            .storage()
            .persistent()
            .get(&proposer_count_key)
            .unwrap_or(0);
        let next_proposer_index = proposer_index
            .checked_add(1)
            .ok_or(ForgeError::ArithmeticOverflow)?;

        // Pull the bond before writing any state. If the proposer lacks
        // balance or the token misbehaves, the invocation reverts here with
        // storage untouched and the counter unmoved.
        transfer_to_contract(&env, &bond.token, &proposer, bond.amount)?;

        let proposal = Proposal {
            proposal_id,
            proposer: proposer.clone(),
            target,
            action,
            for_votes: 0,
            against_votes: 0,
            voting_ends,
            state: ProposalState::Active,
            bond_token: bond.token.clone(),
            bond_amount: bond.amount,
            bond_state: BondState::Posted,
            requires,
            conflicts_with,
        };
        let key = DataKey::Proposal(proposal_id);
        env.storage().instance().set(&DataKey::Count, &proposal_id);
        env.storage().persistent().set(&key, &proposal);
        bump_entry(&env, &key);
        let proposal_policy = GovernancePolicy {
            quorum_bps: active_policy.quorum_bps,
            min_participation: active_policy.min_participation,
            voting_period: effective_duration,
        };
        let policy_key = DataKey::ProposalPolicy(proposal_id);
        env.storage()
            .persistent()
            .set(&policy_key, &proposal_policy);
        bump_entry(&env, &policy_key);
        let start_key = DataKey::VotingStart(proposal_id);
        env.storage().persistent().set(&start_key, &voting_start);
        bump_entry(&env, &start_key);
        let delay_key = DataKey::VotingDelay(proposal_id);
        env.storage().persistent().set(&delay_key, &delay);
        bump_entry(&env, &delay_key);
        bump_instance(&env);
        if let Some(supermajority_bps) = env
            .storage()
            .instance()
            .get::<DataKey, u32>(&DataKey::SupermajorityBps)
        {
            let sm_key = DataKey::ProposalSupermajorityBps(proposal_id);
            env.storage().persistent().set(&sm_key, &supermajority_bps);
            bump_entry(&env, &sm_key);
        }
        let grace: u64 = env
            .storage()
            .instance()
            .get(&DataKey::ExecutionGracePeriod)
            .unwrap_or(0);
        let proposal_grace_key = DataKey::ProposalExecutionGrace(proposal_id);
        env.storage().persistent().set(&proposal_grace_key, &grace);
        bump_entry(&env, &proposal_grace_key);

        vote_data_set(
            &env,
            &DataKey::ProposalSnapshot(proposal_id),
            &ProposalSnapshot {
                proposal_id,
                snapshot_ledger: env.ledger().sequence(),
                snapshot_timestamp: env.ledger().timestamp(),
            },
        );
        env.storage().instance().set(&DataKey::BondHeld, &next_held);
        let proposer_proposal_key = DataKey::ProposerProposal(proposer.clone(), proposer_index);
        env.storage()
            .persistent()
            .set(&proposer_proposal_key, &proposal_id);
        bump_entry(&env, &proposer_proposal_key);
        env.storage()
            .persistent()
            .set(&proposer_count_key, &next_proposer_index);
        bump_entry(&env, &proposer_count_key);
        Self::inc_active_proposals(&env, &proposer)?;
        events::proposed(&env, &proposal);
        events::bond_posted(&env, proposal_id, &bond.token, bond.amount);
        events::snapshot_recorded(&env, proposal_id, env.ledger().sequence());
        Ok(proposal_id)
    }

    fn validate_dependencies(
        env: &Env,
        proposal_id: u64,
        requires: &soroban_sdk::Vec<u64>,
        conflicts_with: Option<u64>,
    ) -> Result<(), ForgeError> {
        let mut seen = Map::<u64, bool>::new(env);
        for id in requires.iter().chain(conflicts_with) {
            if id == proposal_id || seen.contains_key(id) {
                return Err(ForgeError::InvalidInput);
            }
            seen.set(id, true);
            let dependency = Self::get_proposal_impl(env, id)?;
            if matches!(
                dependency.state,
                ProposalState::Executed
                    | ProposalState::Defeated
                    | ProposalState::Cancelled
                    | ProposalState::Expired
                    | ProposalState::Vetoed
            ) {
                return Err(ForgeError::InvalidInput);
            }
        }
        // Iterative DFS with an explicit stack avoids recursive Soroban stack growth.
        let mut stack = requires.clone();
        let mut visited = Map::<u64, bool>::new(env);
        while let Some(id) = stack.pop_back() {
            if id == proposal_id {
                return Err(ForgeError::InvalidInput);
            }
            if visited.contains_key(id) {
                continue;
            }
            visited.set(id, true);
            for parent in Self::get_proposal_impl(env, id)?.requires.iter() {
                stack.push_back(parent);
            }
        }
        Ok(())
    }

    fn check_dependencies(env: &Env, proposal: &Proposal) -> Result<(), ForgeError> {
        for id in proposal.requires.iter() {
            match Self::get_proposal_impl(env, id)?.state {
                ProposalState::Executed => {}
                ProposalState::Cancelled
                | ProposalState::Defeated
                | ProposalState::Expired
                | ProposalState::Vetoed => return Err(ForgeError::ContractInvocationFailed),
                _ => return Err(ForgeError::DeadlineReached),
            }
        }
        if let Some(id) = proposal.conflicts_with {
            if Self::get_proposal_impl(env, id)?.state == ProposalState::Executed {
                return Err(ForgeError::InvalidInput);
            }
        }
        Ok(())
    }

    /// Cast a vote on an active proposal.
    ///
    /// Requires the voter. Each voter may vote exactly once; voting is closed
    /// once the deadline (`voting_ends`) passes.
    pub fn vote(
        env: Env,
        proposal_id: u64,
        voter: Address,
        support: bool,
    ) -> Result<(), ForgeError> {
        Self::governance_token_impl(&env)?;
        let mut proposal = Self::get_proposal_impl(&env, proposal_id)?;
        if proposal.state != ProposalState::Active {
            return Err(ForgeError::InvalidInput);
        }
        let voting_start = env
            .storage()
            .persistent()
            .get(&DataKey::VotingStart(proposal_id))
            .unwrap_or(0);
        if env.ledger().timestamp() < voting_start {
            return Err(ForgeError::InvalidInput);
        }
        if env.ledger().timestamp() >= proposal.voting_ends {
            return Err(ForgeError::DeadlineReached);
        }
        voter.require_auth();

        let vote_key = DataKey::Vote(proposal_id, voter.clone());
        if vote_data_has(&env, &vote_key) {
            return Err(ForgeError::InvalidInput);
        }

        // An account that has delegated its weight may not vote directly.
        if env
            .storage()
            .persistent()
            .has(&DataKey::Delegate(voter.clone()))
        {
            return Err(ForgeError::InvalidInput);
        }

        // Weight already spent on this proposal (by the voter's own earlier
        // vote or by a delegate) cannot be spent again.
        let used_key = DataKey::PowerUsed(proposal_id, voter.clone());
        if env.storage().persistent().has(&used_key) {
            return Err(ForgeError::InvalidInput);
        }

        // Effective weight: the voter's snapshot balance plus all unspent
        // snapshot weight transitively delegated to them.
        let (weight, contributors) = Self::proposal_power(&env, proposal_id, &voter)?;
        if weight == 0 {
            return Err(ForgeError::InvalidInput);
        }
        env.storage().persistent().set(&used_key, &true);
        bump_entry(&env, &used_key);
        for account in contributors.iter() {
            let key = DataKey::PowerUsed(proposal_id, account);
            env.storage().persistent().set(&key, &true);
            bump_entry(&env, &key);
        }

        if support {
            proposal.for_votes = proposal
                .for_votes
                .checked_add(weight)
                .ok_or(ForgeError::ArithmeticOverflow)?;
        } else {
            proposal.against_votes = proposal
                .against_votes
                .checked_add(weight)
                .ok_or(ForgeError::ArithmeticOverflow)?;
        }
        let key = DataKey::Proposal(proposal_id);
        index_voter_proposal(&env, &voter, proposal_id);
        vote_data_set(&env, &vote_key, &true);
        vote_data_set(
            &env,
            &DataKey::VoteReceipt(proposal_id, voter.clone()),
            &VoteReceipt {
                has_voted: true,
                support: Some(support),
                weight,
            },
        );
        vote_data_set(
            &env,
            &DataKey::VoteSnapshot(proposal_id, voter.clone()),
            &(env.ledger().sequence(), env.ledger().timestamp()),
        );
        env.storage().persistent().set(&key, &proposal);
        bump_entry(&env, &key);
        bump_instance(&env);
        events::vote_cast(&env, proposal_id, &voter, support, weight);
        Ok(())
    }

    /// Cast an abstain vote. Abstains count toward participation and retain
    /// the recorded voting weight, but do not change either outcome tally.
    pub fn vote_abstain(env: Env, proposal_id: u64, voter: Address) -> Result<(), ForgeError> {
        Self::governance_token_impl(&env)?;
        let proposal = Self::get_proposal_impl(&env, proposal_id)?;
        if proposal.state != ProposalState::Active {
            return Err(ForgeError::InvalidInput);
        }
        let voting_start = env
            .storage()
            .persistent()
            .get(&DataKey::VotingStart(proposal_id))
            .unwrap_or(0);
        if env.ledger().timestamp() < voting_start {
            return Err(ForgeError::InvalidInput);
        }
        if env.ledger().timestamp() >= proposal.voting_ends {
            return Err(ForgeError::DeadlineReached);
        }
        voter.require_auth();
        let vote_key = DataKey::Vote(proposal_id, voter.clone());
        if vote_data_has(&env, &vote_key) {
            return Err(ForgeError::InvalidInput);
        }
        if env
            .storage()
            .persistent()
            .has(&DataKey::Delegate(voter.clone()))
        {
            return Err(ForgeError::InvalidInput);
        }
        let used_key = DataKey::PowerUsed(proposal_id, voter.clone());
        if env.storage().persistent().has(&used_key) {
            return Err(ForgeError::InvalidInput);
        }
        let (weight, contributors) = Self::proposal_power(&env, proposal_id, &voter)?;
        if weight == 0 {
            return Err(ForgeError::InvalidInput);
        }
        env.storage().persistent().set(&used_key, &true);
        bump_entry(&env, &used_key);
        for account in contributors.iter() {
            let key = DataKey::PowerUsed(proposal_id, account);
            env.storage().persistent().set(&key, &true);
            bump_entry(&env, &key);
        }
        let abstain_key = DataKey::AbstainVotes(proposal_id);
        let abstain_votes: i128 = vote_data_get(&env, &abstain_key).unwrap_or(0);
        let abstain_votes = abstain_votes
            .checked_add(weight)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        vote_data_set(&env, &vote_key, &true);
        vote_data_set(
            &env,
            &DataKey::VoteReceipt(proposal_id, voter.clone()),
            &VoteReceipt {
                has_voted: true,
                support: None,
                weight,
            },
        );
        vote_data_set(
            &env,
            &DataKey::VoteSnapshot(proposal_id, voter.clone()),
            &(env.ledger().sequence(), env.ledger().timestamp()),
        );
        vote_data_set(&env, &abstain_key, &abstain_votes);
        index_voter_proposal(&env, &voter, proposal_id);
        events::vote_abstained(&env, proposal_id, &voter, weight);
        Ok(())
    }

    /// Read the abstain weight for a proposal.
    pub fn get_abstain_votes(env: Env, proposal_id: u64) -> Result<i128, ForgeError> {
        let _proposal = Self::get_proposal_impl(&env, proposal_id)?;
        Ok(vote_data_get(&env, &DataKey::AbstainVotes(proposal_id)).unwrap_or(0))
    }

    pub fn abstain_vote(env: Env, proposal_id: u64, voter: Address) -> Result<(), ForgeError> {
        Self::vote_abstain(env, proposal_id, voter)
    }

    /// Revise an already-cast vote to the opposite direction before the
    /// voting deadline.
    ///
    /// The original weight (locked in the `VoteReceipt` at first-vote time)
    /// is moved from the old tally side to the new side using checked
    /// arithmetic. The token balance is **never re-read**: token transfers
    /// after the initial `vote` call do not affect voting power.
    ///
    /// All state changes are atomic. A failing checked-arithmetic operation
    /// returns an error before any storage write, so a failed revision leaves
    /// tally and receipt unchanged.
    ///
    /// # Errors
    ///
    /// * [`ForgeError::InvalidState`] — proposal is not `Active` (expired,
    ///   cancelled, executed, or defeated).
    /// * [`ForgeError::DeadlineReached`] — voting deadline has passed.
    /// * [`ForgeError::InvalidInput`] — voter has not cast a vote, or `support`
    ///   is the same as the existing direction (unchanged vote).
    pub fn revise_vote(
        env: Env,
        proposal_id: u64,
        voter: Address,
        support: bool,
    ) -> Result<(), ForgeError> {
        // Authorize before reading state so an unauthorized call is rejected
        // before any storage access.
        voter.require_auth();

        let mut proposal = Self::get_proposal_impl(&env, proposal_id)?;

        // Only active proposals may be revised.
        if proposal.state != ProposalState::Active {
            return Err(ForgeError::InvalidState);
        }
        // The deadline boundary matches the `vote` function: strictly before
        // `voting_ends` is open, at or after is closed.
        if env.ledger().timestamp() >= proposal.voting_ends {
            return Err(ForgeError::DeadlineReached);
        }

        let receipt_key = DataKey::VoteReceipt(proposal_id, voter.clone());
        let mut receipt: VoteReceipt =
            vote_data_get(&env, &receipt_key).ok_or(ForgeError::InvalidInput)?;
        if !receipt.has_voted {
            return Err(ForgeError::InvalidInput);
        }

        // Reject no-op revisions: changing to the same direction is not a
        // revision.
        if receipt.support == Some(support) {
            return Err(ForgeError::InvalidInput);
        }

        // Compute the updated tallies before any write so that an overflow
        // leaves all state unchanged.
        let weight = receipt.weight;
        let mut new_abstain: Option<i128> = None;
        let (new_for_votes, new_against_votes) = if receipt.support.is_none() {
            let abstain_key = DataKey::AbstainVotes(proposal_id);
            let abstain_votes: i128 = vote_data_get(&env, &abstain_key).unwrap_or(0);
            let updated_abstain = abstain_votes
                .checked_sub(weight)
                .ok_or(ForgeError::ArithmeticOverflow)?;
            new_abstain = Some(updated_abstain);
            if support {
                let new_for = proposal
                    .for_votes
                    .checked_add(weight)
                    .ok_or(ForgeError::ArithmeticOverflow)?;
                (new_for, proposal.against_votes)
            } else {
                let new_against = proposal
                    .against_votes
                    .checked_add(weight)
                    .ok_or(ForgeError::ArithmeticOverflow)?;
                (proposal.for_votes, new_against)
            }
        } else if support {
            // Switching from against → for: subtract from against, add to for.
            let new_against = proposal
                .against_votes
                .checked_sub(weight)
                .ok_or(ForgeError::ArithmeticOverflow)?;
            let new_for = proposal
                .for_votes
                .checked_add(weight)
                .ok_or(ForgeError::ArithmeticOverflow)?;
            (new_for, new_against)
        } else {
            // Switching from for → against: subtract from for, add to against.
            let new_for = proposal
                .for_votes
                .checked_sub(weight)
                .ok_or(ForgeError::ArithmeticOverflow)?;
            let new_against = proposal
                .against_votes
                .checked_add(weight)
                .ok_or(ForgeError::ArithmeticOverflow)?;
            (new_for, new_against)
        };

        let revisions_key = DataKey::VoteRevisions(proposal_id, voter.clone());
        let revision_count: u32 = vote_data_get(&env, &revisions_key).unwrap_or(0);
        let new_revision_count = revision_count
            .checked_add(1)
            .ok_or(ForgeError::ArithmeticOverflow)?;

        // All arithmetic succeeded — now write.
        proposal.for_votes = new_for_votes;
        proposal.against_votes = new_against_votes;
        receipt.support = Some(support);

        let proposal_key = DataKey::Proposal(proposal_id);
        if let Some(updated_abstain) = new_abstain {
            vote_data_set(&env, &DataKey::AbstainVotes(proposal_id), &updated_abstain);
        }
        vote_data_set(&env, &receipt_key, &receipt);
        vote_data_set(&env, &revisions_key, &new_revision_count);
        env.storage().persistent().set(&proposal_key, &proposal);
        bump_entry(&env, &proposal_key);

        bump_instance(&env);
        events::vote_revised(&env, proposal_id, &voter, support, weight);
        Ok(())
    }

    /// Revise a for/against vote to abstain. The recorded weight moves from
    /// the for/against tally into abstain, which remains participation-only.
    pub fn revise_vote_abstain(
        env: Env,
        proposal_id: u64,
        voter: Address,
    ) -> Result<(), ForgeError> {
        voter.require_auth();
        let mut proposal = Self::get_proposal_impl(&env, proposal_id)?;
        if proposal.state != ProposalState::Active {
            return Err(ForgeError::InvalidState);
        }
        if env.ledger().timestamp() >= proposal.voting_ends {
            return Err(ForgeError::DeadlineReached);
        }
        let receipt_key = DataKey::VoteReceipt(proposal_id, voter.clone());
        let mut receipt: VoteReceipt =
            vote_data_get(&env, &receipt_key).ok_or(ForgeError::InvalidInput)?;
        if !receipt.has_voted || receipt.support.is_none() {
            return Err(ForgeError::InvalidInput);
        }
        let weight = receipt.weight;
        let (new_for, new_against) = if receipt.support == Some(true) {
            (
                proposal
                    .for_votes
                    .checked_sub(weight)
                    .ok_or(ForgeError::ArithmeticOverflow)?,
                proposal.against_votes,
            )
        } else {
            (
                proposal.for_votes,
                proposal
                    .against_votes
                    .checked_sub(weight)
                    .ok_or(ForgeError::ArithmeticOverflow)?,
            )
        };
        let abstain_key = DataKey::AbstainVotes(proposal_id);
        let abstain_votes: i128 = vote_data_get(&env, &abstain_key).unwrap_or(0);
        let new_abstain = abstain_votes
            .checked_add(weight)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        let revisions_key = DataKey::VoteRevisions(proposal_id, voter.clone());
        let revision_count: u32 = vote_data_get(&env, &revisions_key).unwrap_or(0);
        let new_revision_count = revision_count
            .checked_add(1)
            .ok_or(ForgeError::ArithmeticOverflow)?;

        proposal.for_votes = new_for;
        proposal.against_votes = new_against;
        receipt.support = None;
        let proposal_key = DataKey::Proposal(proposal_id);
        vote_data_set(&env, &abstain_key, &new_abstain);
        vote_data_set(&env, &receipt_key, &receipt);
        vote_data_set(&env, &revisions_key, &new_revision_count);
        env.storage().persistent().set(&proposal_key, &proposal);
        bump_entry(&env, &proposal_key);
        events::vote_abstained(&env, proposal_id, &voter, weight);
        Ok(())
    }

    pub fn revise_vote_to_abstain(
        env: Env,
        proposal_id: u64,
        voter: Address,
    ) -> Result<(), ForgeError> {
        Self::revise_vote_abstain(env, proposal_id, voter)
    }

    /// Finalise a proposal once voting has ended, and execute passed proposals.
    ///
    /// Callable by anyone after the deadline (permissionless execution), and
    /// — on the paths that release a bond — permissionless in the token
    /// sense too: contract self-authorization covers the outgoing transfer.
    ///
    /// - An `Active` proposal past deadline transitions to `Succeeded` on a
    ///   strict majority of `for` votes (the bond stays in custody until a
    ///   terminal transition), freeing the proposer's open-proposal slot; or
    ///   to `Defeated` otherwise — forfeiting the bond to the treasury
    ///   **before** the state write and freeing the slot.
    /// - A `Succeeded` proposal performs a real cross-contract call to `target`
    ///   with `action` (`target.execute(action)`). On successful invocation,
    ///   it refunds the bond to the proposer, then transitions to the
    ///   terminal `Executed` state and emits an `Executed` event.
    /// - If the target invocation reverts, `ForgeError::ContractInvocationFailed`
    ///   is returned and the proposal remains `Succeeded` (not `Executed`),
    ///   leaving target state unchanged and the bond in custody.
    /// - If a bond refund/forfeit transfer fails,
    ///   `ForgeError::TokenTransferFailed` is returned and the proposal
    ///   state is untouched (still retryable).
    /// - `Defeated`, `Executed`, `Cancelled`, and still-`Active` proposals
    ///   cannot be executed.
    pub fn execute(env: Env, proposal_id: u64) -> Result<(), ForgeError> {
        let mut proposal = Self::get_proposal_impl(&env, proposal_id)?;
        if env.ledger().timestamp() < proposal.voting_ends {
            return Err(ForgeError::InvalidInput);
        }

        match proposal.state {
            ProposalState::Active => {
                let key = DataKey::Proposal(proposal_id);
                let policy = env
                    .storage()
                    .persistent()
                    .get(&DataKey::ProposalPolicy(proposal_id))
                    .unwrap_or(GovernancePolicy {
                        quorum_bps: 0,
                        min_participation: 0,
                        voting_period: 0,
                    });
                let abstain_votes: i128 =
                    vote_data_get(&env, &DataKey::AbstainVotes(proposal_id)).unwrap_or(0);
                let outcome_votes = proposal
                    .for_votes
                    .checked_add(proposal.against_votes)
                    .ok_or(ForgeError::ArithmeticOverflow)?;
                let total_votes = outcome_votes
                    .checked_add(abstain_votes)
                    .ok_or(ForgeError::ArithmeticOverflow)?;
                // Fixed when the proposal was created, so changing the setting
                // never moves the bar for a vote already under way.
                let supermajority_bps: Option<u32> = env
                    .storage()
                    .persistent()
                    .get(&DataKey::ProposalSupermajorityBps(proposal_id));
                let meets_majority = match supermajority_bps {
                    None => proposal.for_votes > proposal.against_votes,
                    Some(bps) => {
                        if !(5_000..=10_000).contains(&bps) {
                            return Err(ForgeError::InvalidInput);
                        }
                        // A tie never passes, even at a 5000 bps threshold.
                        if proposal.for_votes <= proposal.against_votes {
                            false
                        } else {
                            let lhs = proposal
                                .for_votes
                                .checked_mul(10_000)
                                .ok_or(ForgeError::ArithmeticOverflow)?;
                            // Abstentions count toward participation only.
                            let rhs = outcome_votes
                                .checked_mul(i128::from(bps))
                                .ok_or(ForgeError::ArithmeticOverflow)?;
                            lhs >= rhs
                        }
                    }
                };
                let meets_participation = total_votes >= policy.min_participation;
                let meets_quorum = if policy.quorum_bps > 0 {
                    let for_scaled = proposal
                        .for_votes
                        .checked_mul(10_000)
                        .ok_or(ForgeError::ArithmeticOverflow)?;
                    let req_scaled = outcome_votes
                        .checked_mul(i128::from(policy.quorum_bps))
                        .ok_or(ForgeError::ArithmeticOverflow)?;
                    for_scaled >= req_scaled
                } else {
                    true
                };

                if meets_majority && meets_participation && meets_quorum {
                    proposal.state = ProposalState::Succeeded;
                    env.storage().persistent().set(&key, &proposal);
                    bump_entry(&env, &key);
                    Self::dec_active_proposals(&env, &proposal.proposer);
                    let succeeded_key = DataKey::SucceededAt(proposal_id);
                    env.storage()
                        .persistent()
                        .set(&succeeded_key, &env.ledger().timestamp());
                    bump_entry(&env, &succeeded_key);
                    events::finalised(
                        &env,
                        proposal_id,
                        proposal.state.clone(),
                        proposal.for_votes,
                        proposal.against_votes,
                    );
                    Ok(())
                } else {
                    // Defeat: forfeit the bond to the treasury. Custody
                    // arithmetic and the transfer both run before the state
                    // write, so a failure leaves the proposal `Active`.
                    let bond = Self::bond_config_impl(&env)?;
                    let next_held = Self::bond_held_after_release(&env, proposal.bond_amount)?;
                    transfer_from_contract(
                        &env,
                        &bond.token,
                        &bond.treasury,
                        proposal.bond_amount,
                    )?;

                    proposal.state = ProposalState::Defeated;
                    proposal.bond_state = BondState::Forfeited;
                    env.storage().persistent().set(&key, &proposal);
                    bump_entry(&env, &key);
                    env.storage().instance().set(&DataKey::BondHeld, &next_held);
                    Self::dec_active_proposals(&env, &proposal.proposer);
                    events::finalised(
                        &env,
                        proposal_id,
                        proposal.state.clone(),
                        proposal.for_votes,
                        proposal.against_votes,
                    );
                    events::bond_released(
                        &env,
                        proposal_id,
                        &bond.token,
                        proposal.bond_amount,
                        &bond.treasury,
                        true,
                    );
                    Ok(())
                }
            }
            ProposalState::Succeeded => {
                let grace: u64 = env
                    .storage()
                    .persistent()
                    .get(&DataKey::ProposalExecutionGrace(proposal_id))
                    .unwrap_or(0);
                if grace > 0 {
                    let succeeded_at: u64 = env
                        .storage()
                        .persistent()
                        .get(&DataKey::SucceededAt(proposal_id))
                        .unwrap_or(proposal.voting_ends);
                    let expires_at = succeeded_at
                        .checked_add(grace)
                        .ok_or(ForgeError::ProposalExpired)?;
                    // Refuse without side effects: an error rolls the whole
                    // invocation back, so the bond is settled by the separate
                    // `expire_proposal` call instead.
                    if env.ledger().timestamp() > expires_at {
                        return Err(ForgeError::ProposalExpired);
                    }
                }
                // Finalisation is independent from dispatch ordering: a
                // passed dependent may become Succeeded while it waits, but
                // the target call and bond release stay gated here.
                Self::check_dependencies(&env, &proposal)?;
                let target = &proposal.target;
                let payload_val: Val = proposal.action.clone().into_val(&env);
                let args = soroban_sdk::vec![&env, payload_val];
                let result = env.try_invoke_contract::<(), ForgeError>(
                    target,
                    &Symbol::new(&env, "execute"),
                    args,
                );

                if let Err(_) | Ok(Err(_)) = result {
                    return Err(ForgeError::ContractInvocationFailed);
                }

                // Refund the bond before the terminal state write, so a
                // failed payout reverts the whole invocation — including
                // the target dispatch above — and leaves the proposal
                // retryable in `Succeeded`.
                let bond = Self::bond_config_impl(&env)?;
                let next_held = Self::bond_held_after_release(&env, proposal.bond_amount)?;
                transfer_from_contract(
                    &env,
                    &bond.token,
                    &proposal.proposer,
                    proposal.bond_amount,
                )?;

                proposal.state = ProposalState::Executed;
                proposal.bond_state = BondState::Refunded;
                let key = DataKey::Proposal(proposal_id);
                env.storage().persistent().set(&key, &proposal);
                bump_entry(&env, &key);
                env.storage().instance().set(&DataKey::BondHeld, &next_held);
                events::finalised(
                    &env,
                    proposal_id,
                    proposal.state.clone(),
                    proposal.for_votes,
                    proposal.against_votes,
                );
                events::bond_released(
                    &env,
                    proposal_id,
                    &bond.token,
                    proposal.bond_amount,
                    &proposal.proposer,
                    false,
                );
                Ok(())
            }
            ProposalState::Defeated
            | ProposalState::Executed
            | ProposalState::Cancelled
            | ProposalState::Expired
            | ProposalState::Queued
            | ProposalState::Vetoed => Err(ForgeError::InvalidInput),
        }
    }

    /// Withdraw an active proposal before it is executed.
    ///
    /// Requires the original proposer. A proposal may be cancelled even after
    /// voting ends and quorum is met, as long as it has not been executed (or
    /// already cancelled). A cancelled proposal is terminal: further votes and
    /// execution are rejected, and its open-proposal slot is freed.
    ///
    /// The bond is refunded to the proposer in this same call: transfer
    /// first, then the `Cancelled` state write — a failed refund surfaces
    /// `TokenTransferFailed` with the proposal still `Active`.
    ///
    /// * [`ForgeError::NotFound`] — no proposal with this id.
    /// * [`ForgeError::Unauthorized`] — `proposer` is not the original proposer.
    /// * [`ForgeError::InvalidInput`] — the proposal is no longer `Active`.
    /// * [`ForgeError::TokenTransferFailed`] — the bond refund failed.
    pub fn cancel_proposal(
        env: Env,
        proposal_id: u64,
        proposer: Address,
    ) -> Result<(), ForgeError> {
        let mut proposal = Self::get_proposal_impl(&env, proposal_id)?;
        if proposal.state != ProposalState::Active {
            return Err(ForgeError::InvalidInput);
        }
        if proposer != proposal.proposer {
            return Err(ForgeError::Unauthorized);
        }
        proposer.require_auth();

        let delay: u64 = env
            .storage()
            .persistent()
            .get(&DataKey::VotingDelay(proposal_id))
            .unwrap_or(0);
        let voting_start: u64 = env
            .storage()
            .persistent()
            .get(&DataKey::VotingStart(proposal_id))
            .unwrap_or(0);
        let now = env.ledger().timestamp();
        let voting_started = if delay > 0 {
            now >= voting_start
        } else {
            now > voting_start || proposal.for_votes > 0 || proposal.against_votes > 0
        };
        if voting_started {
            return Err(ForgeError::InvalidInput);
        }

        // Refund before the terminal state write, mirroring `execute`.
        let bond = Self::bond_config_impl(&env)?;
        let next_held = Self::bond_held_after_release(&env, proposal.bond_amount)?;
        transfer_from_contract(&env, &bond.token, &proposal.proposer, proposal.bond_amount)?;

        proposal.state = ProposalState::Cancelled;
        proposal.bond_state = BondState::Refunded;
        let key = DataKey::Proposal(proposal_id);
        env.storage().persistent().set(&key, &proposal);
        bump_entry(&env, &key);
        env.storage().instance().set(&DataKey::BondHeld, &next_held);
        Self::dec_active_proposals(&env, &proposal.proposer);
        events::bond_released(
            &env,
            proposal_id,
            &bond.token,
            proposal.bond_amount,
            &proposal.proposer,
            false,
        );
        Ok(())
    }

    /// Read a stored proposal by id (read-only view).
    pub fn get_proposal(env: Env, proposal_id: u64) -> Result<Proposal, ForgeError> {
        Self::get_proposal_impl(&env, proposal_id)
    }

    /// Look up up to [`MAX_BATCH_PROPOSAL_LOOKUP`] proposals by ID in the order given.
    /// Missing IDs yield [`ProposalLookupResult::Missing`] instead of failing the call.
    pub fn get_proposals_batch(
        env: Env,
        proposal_ids: soroban_sdk::Vec<u64>,
    ) -> Result<soroban_sdk::Vec<ProposalLookupResult>, ForgeError> {
        if proposal_ids.len() > MAX_BATCH_PROPOSAL_LOOKUP {
            return Err(ForgeError::InvalidInput);
        }

        let mut results = soroban_sdk::Vec::new(&env);
        for proposal_id in proposal_ids.iter() {
            let entry = match Self::get_proposal_impl(&env, proposal_id) {
                Ok(proposal) => ProposalLookupResult::Found(proposal),
                Err(_) => ProposalLookupResult::Missing(proposal_id),
            };
            results.push_back(entry);
        }
        Ok(results)
    }

    /// Read a read-only proposal status summary (read-only view).
    ///
    /// Pure view: never writes storage, extends TTLs, or emits events. An
    /// unknown proposal yields [`ForgeError::NotFound`]. A `Succeeded`
    /// proposal is executable once voting has closed and all dependencies
    /// are satisfied; it stays retryable while its bond is still in custody
    /// and no dependency has permanently blocked execution.
    pub fn get_proposal_status(env: Env, proposal_id: u64) -> Result<ProposalStatus, ForgeError> {
        let proposal = Self::get_proposal_impl(&env, proposal_id)?;
        let dependency_check = Self::check_dependencies(&env, &proposal);
        let succeeded = proposal.state == ProposalState::Succeeded;
        let active = proposal.state == ProposalState::Active;
        let deadline_passed = env.ledger().timestamp() >= proposal.voting_ends;
        let dependencies_met = dependency_check.is_ok();
        let dependencies_recoverable =
            matches!(dependency_check, Ok(()) | Err(ForgeError::DeadlineReached));
        let grace: u64 = env
            .storage()
            .persistent()
            .get(&DataKey::ProposalExecutionGrace(proposal_id))
            .unwrap_or(0);
        let succeeded_at: u64 = env
            .storage()
            .persistent()
            .get(&DataKey::SucceededAt(proposal_id))
            .unwrap_or(proposal.voting_ends);
        let unexpired = if succeeded && grace > 0 {
            succeeded_at
                .checked_add(grace)
                .map(|expires_at| env.ledger().timestamp() <= expires_at)
                .unwrap_or(false)
        } else {
            true
        };
        let displayed_state = if succeeded && !unexpired {
            ProposalState::Expired
        } else {
            proposal.state.clone()
        };
        Ok(ProposalStatus {
            against_votes: proposal.against_votes,
            for_votes: proposal.for_votes,
            is_executable: succeeded && unexpired && deadline_passed && dependencies_met,
            is_retryable: succeeded
                && unexpired
                && proposal.bond_state == BondState::Posted
                && dependencies_recoverable,
            proposal_id: proposal.proposal_id,
            state: displayed_state,
            voting_ends: if active { proposal.voting_ends } else { 0 },
        })
    }

    /// Return a proposal's dependency edges for indexers.
    pub fn get_dependencies(env: Env, proposal_id: u64) -> Result<DependencyView, ForgeError> {
        let proposal = Self::get_proposal_impl(&env, proposal_id)?;
        Ok(DependencyView {
            requires: proposal.requires,
            conflicts_with: proposal.conflicts_with,
        })
    }

    /// Return the total number of proposals created (read-only view).
    pub fn get_proposal_count(env: Env) -> u64 {
        env.storage().instance().get(&DataKey::Count).unwrap_or(0)
    }

    /// Read a paginated slice of proposals ordered by proposal ID (read-only view).
    ///
    /// Bounds clamping:
    /// - `limit == 0` returns `ForgeError::InvalidInput`.
    /// - If `offset >= total`, returns an empty `Vec`.
    /// - Returns at most `limit` items without overflowing.
    pub fn get_proposals(
        env: Env,
        offset: u32,
        limit: u32,
    ) -> Result<soroban_sdk::Vec<Proposal>, ForgeError> {
        if limit == 0 {
            return Err(ForgeError::InvalidInput);
        }

        let total: u64 = env.storage().instance().get(&DataKey::Count).unwrap_or(0);
        let offset_u64 = u64::from(offset);
        if offset_u64 >= total {
            return Ok(soroban_sdk::Vec::new(&env));
        }

        let start = offset_u64
            .checked_add(1)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        let limit_u64 = u64::from(limit);
        let end = total.min(offset_u64.saturating_add(limit_u64));

        let mut proposals = soroban_sdk::Vec::new(&env);
        for id in start..=end {
            let proposal = Self::get_proposal_impl(&env, id)?;
            proposals.push_back(proposal);
        }

        Ok(proposals)
    }

    /// Read the ids of proposals whose current status matches `state`
    /// (read-only view).
    ///
    /// The status of each proposal is read through [`Self::get_proposal_status`],
    /// so the filter always agrees with that view. Work is bounded by the page
    /// size: at most `limit` consecutive proposal ids after `offset` are
    /// examined, and the matching ids among them are returned in ascending
    /// order. A page can therefore be shorter than `limit` (or empty) while
    /// more matches exist on later pages; keep paging until `offset` reaches
    /// `get_proposal_count`.
    ///
    /// Bounds clamping:
    /// - `limit == 0` returns `ForgeError::InvalidInput`.
    /// - If `offset >= total`, returns an empty `Vec`.
    pub fn get_proposal_ids_by_status(
        env: Env,
        state: ProposalState,
        offset: u32,
        limit: u32,
    ) -> Result<soroban_sdk::Vec<u64>, ForgeError> {
        if limit == 0 {
            return Err(ForgeError::InvalidInput);
        }

        let mut ids = soroban_sdk::Vec::new(&env);
        let total: u64 = env.storage().instance().get(&DataKey::Count).unwrap_or(0);
        let offset_u64 = u64::from(offset);
        if offset_u64 >= total {
            return Ok(ids);
        }

        let start = offset_u64
            .checked_add(1)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        let end = total.min(offset_u64.saturating_add(u64::from(limit)));
        for id in start..=end {
            if Self::get_proposal_status(env.clone(), id)?.state == state {
                ids.push_back(id);
            }
        }

        Ok(ids)
    }

    /// Read a bounded page of proposal IDs created by `proposer`.
    ///
    /// `cursor` is the zero-based offset in the append-only proposer index.
    /// A zero limit or a limit above [`MAX_PROPOSALS_BY_PROPOSER_PAGE_SIZE`]
    /// is rejected.
    pub fn get_proposals_by_proposer(
        env: Env,
        proposer: Address,
        cursor: u64,
        limit: u32,
    ) -> Result<ProposalIdsPage, ForgeError> {
        if limit == 0 || limit > MAX_PROPOSALS_BY_PROPOSER_PAGE_SIZE {
            return Err(ForgeError::InvalidInput);
        }

        let total: u64 = env
            .storage()
            .persistent()
            .get(&DataKey::ProposerProposalCount(proposer.clone()))
            .unwrap_or(0);
        let end = cursor.saturating_add(u64::from(limit)).min(total);
        let mut proposal_ids = soroban_sdk::Vec::new(&env);
        for index in cursor..end {
            let proposal_id: u64 = env
                .storage()
                .persistent()
                .get(&DataKey::ProposerProposal(proposer.clone(), index))
                .ok_or(ForgeError::NotFound)?;
            proposal_ids.push_back(proposal_id);
        }

        Ok(ProposalIdsPage {
            proposal_ids,
            next_cursor: if end < total { Some(end) } else { None },
        })
    }

    /// Read the immutable vote receipt recorded for `voter` on `proposal_id`.
    ///
    /// This is a read-only view: it never writes storage, extends TTLs, or
    /// recalculates voting power. A voter that has not voted receives
    /// `has_voted: false`, `support: None`, and `weight: 0`. A malformed
    /// `voter` address is rejected by the Soroban host before this query runs
    /// (the shared error registry documents bad addresses as `InvalidInput`).
    ///
    /// # Errors
    ///
    /// * [`ForgeError::NotFound`] — no proposal with this id.
    pub fn get_vote_receipt(
        env: Env,
        proposal_id: u64,
        voter: Address,
    ) -> Result<VoteReceipt, ForgeError> {
        // Verify the proposal exists; this is a pure read.
        Self::get_proposal_impl(&env, proposal_id)?;
        let key = DataKey::VoteReceipt(proposal_id, voter);
        Ok(vote_data_get(&env, &key).unwrap_or(VoteReceipt {
            has_voted: false,
            support: None,
            weight: 0,
        }))
    }

    /// Read the proposal-level snapshot metadata (snapshot ledger sequence and
    /// timestamp recorded when `proposal_id` was created).
    ///
    /// # Errors
    ///
    /// * [`ForgeError::NotFound`] — no proposal with this id.
    pub fn get_proposal_snapshot(
        env: Env,
        proposal_id: u64,
    ) -> Result<ProposalSnapshot, ForgeError> {
        Self::proposal_snapshot_impl(&env, proposal_id)
    }

    /// Read the vote-power snapshot for `voter` on `proposal_id` (read-only view).
    ///
    /// Exposes the snapshot ledger sequence, timestamp, and immutable recorded
    /// weight. For a non-voter on an existing proposal, returns `has_voted: false`,
    /// `support: None`, `weight: 0`, and the proposal's creation snapshot ledger
    /// and timestamp. Returns [`ForgeError::NotFound`] for an unknown proposal.
    pub fn get_vote_snapshot(
        env: Env,
        proposal_id: u64,
        voter: Address,
    ) -> Result<VoteSnapshot, ForgeError> {
        let proposal_snapshot = Self::proposal_snapshot_impl(&env, proposal_id)?;
        let receipt: VoteReceipt =
            vote_data_get(&env, &DataKey::VoteReceipt(proposal_id, voter.clone())).unwrap_or(
                VoteReceipt {
                    has_voted: false,
                    support: None,
                    weight: 0,
                },
            );
        let (snapshot_ledger, snapshot_timestamp) = if receipt.has_voted {
            vote_data_get(&env, &DataKey::VoteSnapshot(proposal_id, voter)).unwrap_or((
                proposal_snapshot.snapshot_ledger,
                proposal_snapshot.snapshot_timestamp,
            ))
        } else {
            (
                proposal_snapshot.snapshot_ledger,
                proposal_snapshot.snapshot_timestamp,
            )
        };
        Ok(VoteSnapshot {
            proposal_id,
            has_voted: receipt.has_voted,
            support: receipt.support,
            weight: receipt.weight,
            snapshot_ledger,
            snapshot_timestamp,
        })
    }

    /// Read the recorded voting weight for `voter` on `proposal_id` (read-only view).
    ///
    /// Returns `Ok(0)` for an address that has not voted on the proposal, and
    /// [`ForgeError::NotFound`] for an unknown proposal id.
    pub fn get_voter_weight(
        env: Env,
        proposal_id: u64,
        voter: Address,
    ) -> Result<i128, ForgeError> {
        Self::get_proposal_impl(&env, proposal_id)?;
        let receipt: Option<VoteReceipt> =
            vote_data_get(&env, &DataKey::VoteReceipt(proposal_id, voter));
        Ok(receipt.map_or(0, |r| r.weight))
    }

    fn proposal_snapshot_impl(env: &Env, proposal_id: u64) -> Result<ProposalSnapshot, ForgeError> {
        Self::get_proposal_impl(env, proposal_id)?;
        Ok(
            vote_data_get(env, &DataKey::ProposalSnapshot(proposal_id)).unwrap_or(
                ProposalSnapshot {
                    proposal_id,
                    snapshot_ledger: 0,
                    snapshot_timestamp: 0,
                },
            ),
        )
    }

    /// Return indexed proposal ids in first-vote order (oldest first).
    ///
    /// `cursor` is a zero-based offset; `limit` is clamped to
    /// [`MAX_VOTER_PAGE_SIZE`]. An unknown voter, zero limit or exhausted
    /// cursor returns an empty page. Revisions leave the index unchanged.
    /// This read-only view indexes first votes cast after the feature is
    /// installed; earlier votes remain accessible through `has_voted`.
    pub fn proposals_for_voter(
        env: Env,
        voter: Address,
        cursor: u32,
        limit: u32,
    ) -> VoterProposalsPage {
        let ids: soroban_sdk::Vec<u64> = env
            .storage()
            .persistent()
            .get(&DataKey::VoterProposals(voter))
            .unwrap_or_else(|| soroban_sdk::Vec::new(&env));
        let total = ids.len();
        let limit = limit.min(MAX_VOTER_PAGE_SIZE);
        if limit == 0 || cursor >= total {
            return VoterProposalsPage {
                ids: soroban_sdk::Vec::new(&env),
                total,
                next_cursor: None,
            };
        }
        let end = cursor.saturating_add(limit).min(total);
        VoterProposalsPage {
            ids: ids.slice(cursor..end),
            total,
            next_cursor: (end < total).then_some(end),
        }
    }

    /// Check whether `voter` has voted on `proposal_id` (read-only view).
    ///
    /// Returns [`ForgeError::NotFound`] if `proposal_id` does not exist.
    pub fn has_voted(env: Env, proposal_id: u64, voter: Address) -> Result<bool, ForgeError> {
        Self::get_proposal_impl(&env, proposal_id)?;
        let vote_key = DataKey::Vote(proposal_id, voter);
        Ok(vote_data_has(&env, &vote_key))
    }

    /// How many times `voter` revised their vote on `proposal_id` via
    /// [`Self::revise_vote`] (0 if never revised or never voted).
    ///
    /// Returns [`ForgeError::NotFound`] if `proposal_id` does not exist.
    pub fn get_vote_revision_count(
        env: Env,
        proposal_id: u64,
        voter: Address,
    ) -> Result<u32, ForgeError> {
        Self::get_proposal_impl(&env, proposal_id)?;
        Ok(vote_data_get(&env, &DataKey::VoteRevisions(proposal_id, voter)).unwrap_or(0))
    }

    /// Load the bond configuration, or `NotInitialized` if the contract was
    /// never configured (internal, reference-taking form of
    /// [`Self::get_bond_config`]).
    fn bond_config_impl(env: &Env) -> Result<BondConfig, ForgeError> {
        env.storage()
            .instance()
            .get(&DataKey::Bond)
            .ok_or(ForgeError::NotInitialized)
    }

    /// The running total of bonds currently in custody. Absent only if the
    /// configuration itself is absent (then `bond_config_impl` fails first).
    fn bond_held(env: &Env) -> i128 {
        env.storage()
            .instance()
            .get(&DataKey::BondHeld)
            .unwrap_or(0)
    }

    /// Custody total left after paying out `amount` of a bond.
    ///
    /// Locked votes share this contract's token balance, so a payout above
    /// the bonds held would not fail at the token: it would spend voters'
    /// deposits. Reject it here.
    fn bond_held_after_release(env: &Env, amount: i128) -> Result<i128, ForgeError> {
        let next = Self::bond_held(env)
            .checked_sub(amount)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        if next < 0 {
            return Err(ForgeError::TokenTransferFailed);
        }
        Ok(next)
    }

    fn get_proposal_impl(env: &Env, proposal_id: u64) -> Result<Proposal, ForgeError> {
        env.storage()
            .persistent()
            .get(&DataKey::Proposal(proposal_id))
            .ok_or(ForgeError::NotFound)
    }

    /// Permissionless keeper: bump the proposal entry's TTL without changing
    /// any state. The existence check is deliberate — touching a missing
    /// id must fail loudly with `ForgeError::NotFound`.
    pub fn touch_ttl(env: Env, proposal_id: u64) -> Result<(), ForgeError> {
        let key = DataKey::Proposal(proposal_id);
        if !env.storage().persistent().has(&key) {
            return Err(ForgeError::NotFound);
        }
        bump_entry(&env, &key);
        bump_instance(&env);
        Ok(())
    }

    /// Read how many proposals `proposer` has open (not yet finalized, cancelled, or defeated).
    pub fn get_active_proposal_count(env: Env, proposer: Address) -> u32 {
        Self::active_proposal_count(&env, &proposer)
    }

    fn active_proposal_count(env: &Env, proposer: &Address) -> u32 {
        vote_data_get(env, &DataKey::ActiveProposalCount(proposer.clone())).unwrap_or(0)
    }

    fn inc_active_proposals(env: &Env, proposer: &Address) -> Result<(), ForgeError> {
        let current = Self::active_proposal_count(env, proposer);
        let next = current
            .checked_add(1)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        vote_data_set(env, &DataKey::ActiveProposalCount(proposer.clone()), &next);
        Ok(())
    }

    fn dec_active_proposals(env: &Env, proposer: &Address) {
        let next = Self::active_proposal_count(env, proposer).saturating_sub(1);
        vote_data_set(env, &DataKey::ActiveProposalCount(proposer.clone()), &next);
    }

    /// Delegate `from`'s voting weight to `to`.
    ///
    /// Requires `from.require_auth()`. Self-delegation and cycles are rejected.
    /// Chains longer than [`MAX_DELEGATION_DEPTH`] hops are also rejected.
    pub fn delegate(env: Env, from: Address, to: Address) -> Result<(), ForgeError> {
        if from == to {
            return Err(ForgeError::InvalidInput);
        }
        from.require_auth();

        // Verify the governance token exists (contract must be initialised).
        Self::governance_token_impl(&env)?;

        // Walk the chain starting at `to` to detect cycles and enforce depth.
        // The chain we are creating is: … → from → to → …, so count the
        // longest chain already delegating into `from`, plus this hop, plus
        // every hop downstream of `to`.
        let mut depth: u32 = Self::upstream_depth(&env, &from, 0)
            .checked_add(1)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        if depth > MAX_DELEGATION_DEPTH {
            return Err(ForgeError::InvalidInput);
        }
        let mut cursor = to.clone();
        loop {
            if cursor == from {
                // Cycle detected.
                return Err(ForgeError::InvalidInput);
            }
            match env
                .storage()
                .persistent()
                .get::<DataKey, Address>(&DataKey::Delegate(cursor.clone()))
            {
                None => break,
                Some(next) => {
                    depth = depth.checked_add(1).ok_or(ForgeError::ArithmeticOverflow)?;
                    if depth > MAX_DELEGATION_DEPTH {
                        return Err(ForgeError::InvalidInput);
                    }
                    cursor = next;
                }
            }
        }

        // If `from` already had a delegate, remove `from` from that delegate's delegators list.
        if let Some(old_to) = env
            .storage()
            .persistent()
            .get::<DataKey, Address>(&DataKey::Delegate(from.clone()))
        {
            Self::remove_delegator(&env, &old_to, &from);
        }

        // Record from → to.
        env.storage()
            .persistent()
            .set(&DataKey::Delegate(from.clone()), &to);

        // Add `from` to `to`'s delegators set.
        Self::add_delegator(&env, &to, &from);

        events::delegated(&env, &from, &to);
        Ok(())
    }

    /// Remove `from`'s active delegation, restoring direct voting.
    pub fn undelegate(env: Env, from: Address) -> Result<(), ForgeError> {
        from.require_auth();

        // Verify the governance token exists (contract must be initialised).
        Self::governance_token_impl(&env)?;

        if let Some(to) = env
            .storage()
            .persistent()
            .get::<DataKey, Address>(&DataKey::Delegate(from.clone()))
        {
            env.storage()
                .persistent()
                .remove(&DataKey::Delegate(from.clone()));
            Self::remove_delegator(&env, &to, &from);
            events::undelegated(&env, &from);
        }
        Ok(())
    }

    /// Return the address `account` has delegated to, or `None` (read-only).
    pub fn get_delegate(env: Env, account: Address) -> Option<Address> {
        env.storage().persistent().get(&DataKey::Delegate(account))
    }

    /// Lock `amount` governance tokens from `account` as voting weight.
    pub fn deposit_votes(env: Env, account: Address, amount: i128) -> Result<i128, ForgeError> {
        account.require_auth();
        if amount <= 0 {
            return Err(ForgeError::InvalidInput);
        }
        let governance_token = Self::governance_token_impl(&env)?;
        let balance = Self::deposit_impl(&env, &account)
            .checked_add(amount)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        let total = Self::total_deposits_impl(&env)
            .checked_add(amount)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        transfer_to_contract(&env, &governance_token, &account, amount)?;
        Self::record_deposit(&env, &account, balance, total);
        events::votes_deposited(&env, &account, amount, balance);
        Ok(balance)
    }

    /// Return `amount` locked governance tokens to `account`.
    pub fn withdraw_votes(env: Env, account: Address, amount: i128) -> Result<i128, ForgeError> {
        account.require_auth();
        if amount <= 0 {
            return Err(ForgeError::InvalidInput);
        }
        let governance_token = Self::governance_token_impl(&env)?;
        let deposit = Self::deposit_impl(&env, &account);
        if amount > deposit {
            return Err(ForgeError::InsufficientFunds);
        }
        let balance = deposit - amount;
        let total = Self::total_deposits_impl(&env)
            .checked_sub(amount)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        Self::record_deposit(&env, &account, balance, total);
        transfer_from_contract(&env, &governance_token, &account, amount)?;
        events::votes_withdrawn(&env, &account, amount, balance);
        Ok(balance)
    }

    /// Governance tokens `account` currently has locked (read-only).
    pub fn get_deposit(env: Env, account: Address) -> i128 {
        Self::deposit_impl(&env, &account)
    }

    /// Governance tokens locked by all accounts (read-only).
    pub fn get_total_deposits(env: Env) -> i128 {
        Self::total_deposits_impl(&env)
    }

    /// Balance `account` carries on `proposal_id` (read-only).
    pub fn get_snapshot_balance(
        env: Env,
        proposal_id: u64,
        account: Address,
    ) -> Result<i128, ForgeError> {
        Self::governance_token_impl(&env)?;
        Self::get_proposal_impl(&env, proposal_id)?;
        Ok(Self::snapshot_balance_impl(&env, proposal_id, &account))
    }

    /// Weight `account` could cast on `proposal_id` right now (read-only).
    pub fn get_voting_power_at(
        env: Env,
        proposal_id: u64,
        account: Address,
    ) -> Result<i128, ForgeError> {
        Self::governance_token_impl(&env)?;
        Self::get_proposal_impl(&env, proposal_id)?;
        let spent = env
            .storage()
            .persistent()
            .has(&DataKey::PowerUsed(proposal_id, account.clone()))
            || env
                .storage()
                .persistent()
                .has(&DataKey::Delegate(account.clone()));
        if spent {
            return Ok(0);
        }
        Ok(Self::proposal_power(&env, proposal_id, &account)?.0)
    }

    /// Return the effective voting power of `account` (read-only).
    ///
    /// Effective power = own locked balance + sum of delegated-in weight
    /// (transitively, via BFS), minus own balance when the account has
    /// delegated its weight away. Wallet balances do not count.
    pub fn get_voting_power(env: Env, account: Address) -> i128 {
        Self::voting_power_impl(&env, &account)
    }

    fn governance_token_impl(env: &Env) -> Result<Address, ForgeError> {
        env.storage()
            .instance()
            .get(&DataKey::GovernanceToken)
            .ok_or(ForgeError::NotInitialized)
    }

    fn total_deposits_impl(env: &Env) -> i128 {
        env.storage()
            .instance()
            .get(&DataKey::TotalDeposits)
            .unwrap_or(0)
    }

    fn checkpoints_impl(env: &Env, account: &Address) -> soroban_sdk::Vec<(u32, i128)> {
        env.storage()
            .persistent()
            .get(&DataKey::Checkpoints(account.clone()))
            .unwrap_or_else(|| soroban_sdk::Vec::new(env))
    }

    /// Current locked balance: the account's most recent checkpoint.
    fn deposit_impl(env: &Env, account: &Address) -> i128 {
        Self::checkpoints_impl(env, account)
            .last()
            .map_or(0, |(_, balance)| balance)
    }

    /// Store `account`'s new locked balance as a checkpoint, and the new total.
    fn record_deposit(env: &Env, account: &Address, balance: i128, total: i128) {
        let ledger = env.ledger().sequence();
        let mut list = Self::checkpoints_impl(env, account);
        // Several changes in one ledger collapse to the last one, so a deposit
        // withdrawn within its own ledger never carries weight.
        if matches!(list.last(), Some((last, _)) if last == ledger) {
            list.pop_back();
        }
        list.push_back((ledger, balance));
        // Dropping the oldest entry can only lower an account's weight on an
        // old proposal, never raise it.
        if list.len() > MAX_CHECKPOINTS {
            list.pop_front();
        }
        let key = DataKey::Checkpoints(account.clone());
        env.storage().persistent().set(&key, &list);
        bump_entry(env, &key);
        env.storage()
            .instance()
            .set(&DataKey::TotalDeposits, &total);
        bump_instance(env);
    }

    /// Locked balance `account` carries on `proposal_id`: the latest checkpoint
    /// taken strictly before the proposal's creation ledger. Zero when the
    /// proposal has no recorded snapshot; falling back to a current balance
    /// would let the same tokens be counted twice.
    fn snapshot_balance_impl(env: &Env, proposal_id: u64, account: &Address) -> i128 {
        let snapshot: Option<ProposalSnapshot> =
            vote_data_get(env, &DataKey::ProposalSnapshot(proposal_id));
        let Some(snapshot) = snapshot else {
            return 0;
        };
        let mut recorded: i128 = 0;
        for (ledger, balance) in Self::checkpoints_impl(env, account).iter() {
            if ledger >= snapshot.snapshot_ledger {
                break;
            }
            recorded = balance;
        }
        recorded
    }

    /// Snapshot weight `account` would cast on `proposal_id`, plus the
    /// delegators whose unspent weight it absorbs. Delegators already spent on
    /// this proposal contribute nothing (their sub-delegators still do).
    fn proposal_power(
        env: &Env,
        proposal_id: u64,
        account: &Address,
    ) -> Result<(i128, soroban_sdk::Vec<Address>), ForgeError> {
        let mut total = Self::snapshot_balance_impl(env, proposal_id, account);
        let mut contributors: soroban_sdk::Vec<Address> = soroban_sdk::Vec::new(env);
        let mut queue: soroban_sdk::Vec<(Address, Address)> = soroban_sdk::Vec::new(env);
        let direct: soroban_sdk::Vec<Address> = env
            .storage()
            .persistent()
            .get(&DataKey::Delegators(account.clone()))
            .unwrap_or_else(|| soroban_sdk::Vec::new(env));
        for d in direct.iter() {
            queue.push_back((d, account.clone()));
        }
        while let Some((delegator, parent)) = queue.pop_back() {
            match env
                .storage()
                .persistent()
                .get::<DataKey, Address>(&DataKey::Delegate(delegator.clone()))
            {
                Some(ref target) if *target == parent => {}
                _ => continue,
            }
            if !env
                .storage()
                .persistent()
                .has(&DataKey::PowerUsed(proposal_id, delegator.clone()))
            {
                let weight = Self::snapshot_balance_impl(env, proposal_id, &delegator);
                total = total
                    .checked_add(weight)
                    .ok_or(ForgeError::ArithmeticOverflow)?;
                // A zero snapshot is permanent, so it needs no spent marker.
                if weight > 0 {
                    contributors.push_back(delegator.clone());
                }
            }
            let sub: soroban_sdk::Vec<Address> = env
                .storage()
                .persistent()
                .get(&DataKey::Delegators(delegator.clone()))
                .unwrap_or_else(|| soroban_sdk::Vec::new(env));
            for d in sub.iter() {
                queue.push_back((d, delegator.clone()));
            }
        }
        Ok((total, contributors))
    }

    /// Internal: compute effective voting power for `account`.
    ///
    /// An account that has delegated away its own weight returns 0.
    /// Otherwise: own balance + BFS sum over the Delegators tree.
    fn voting_power_impl(env: &Env, account: &Address) -> i128 {
        // If `account` itself has delegated, it contributes zero (its balance
        // went to the delegate). Still walk incoming delegations so a delegate
        // of `account` can contribute to `account`'s effective weight.
        //
        // Actually: if `account` has delegated, the question of "account's
        // effective voting weight" is 0 — it cannot vote. The power is added
        // to whoever `account` delegates to.
        //
        // For the purpose of `get_voting_power`, we return the weight that
        // `account` *would cast* if it voted, which is 0 when it has delegated.
        if env
            .storage()
            .persistent()
            .has(&DataKey::Delegate(account.clone()))
        {
            return 0;
        }

        // BFS: collect all accounts that transitively delegated to `account`.
        // The effective weight is the sum of their own balances (excluding
        // those that have themselves further delegated — which cannot happen
        // in a tree, but guard anyway).
        let mut total: i128 = Self::deposit_impl(env, account);

        // Queue starts with `account`'s direct delegators.
        let delegators: soroban_sdk::Vec<Address> = env
            .storage()
            .persistent()
            .get(&DataKey::Delegators(account.clone()))
            .unwrap_or_else(|| soroban_sdk::Vec::new(env));

        // Each queue entry pairs a delegator with the address it should be
        // delegating to, so nested delegators are checked against their own
        // parent rather than against `account`.
        let mut queue: soroban_sdk::Vec<(Address, Address)> = soroban_sdk::Vec::new(env);
        for d in delegators.iter() {
            queue.push_back((d, account.clone()));
        }

        while let Some((delegator, parent)) = queue.pop_back() {
            // A delegator that has re-delegated elsewhere is skipped (this
            // should not occur in a consistent tree, but be defensive).
            match env
                .storage()
                .persistent()
                .get::<DataKey, Address>(&DataKey::Delegate(delegator.clone()))
            {
                Some(ref target) if *target == parent => {}
                // The delegator chain leads somewhere else — skip.
                Some(_) => continue,
                // No delegation entry at all — skip (defensive).
                None => continue,
            }
            total = total.saturating_add(Self::deposit_impl(env, &delegator));
            // Recurse into this delegator's own delegators (sub-tree).
            let sub: soroban_sdk::Vec<Address> = env
                .storage()
                .persistent()
                .get(&DataKey::Delegators(delegator.clone()))
                .unwrap_or_else(|| soroban_sdk::Vec::new(env));
            for d in sub.iter() {
                queue.push_back((d, delegator.clone()));
            }
        }

        total
    }

    /// Length of the longest delegation chain ending at `account`, i.e. the
    /// number of hops from the furthest transitive delegator to `account`.
    ///
    /// Existing chains are already bounded by [`MAX_DELEGATION_DEPTH`]; if the
    /// walk ever goes deeper it reports a chain past the limit so the caller
    /// rejects the new hop.
    fn upstream_depth(env: &Env, account: &Address, level: u32) -> u32 {
        if level > MAX_DELEGATION_DEPTH {
            return MAX_DELEGATION_DEPTH.saturating_add(1);
        }
        let delegators: soroban_sdk::Vec<Address> = env
            .storage()
            .persistent()
            .get(&DataKey::Delegators(account.clone()))
            .unwrap_or_else(|| soroban_sdk::Vec::new(env));
        let mut longest: u32 = 0;
        for d in delegators.iter() {
            let hops = Self::upstream_depth(env, &d, level.saturating_add(1)).saturating_add(1);
            if hops > longest {
                longest = hops;
            }
        }
        longest
    }

    /// Add `delegator` to the set of addresses that delegate to `target`.
    fn add_delegator(env: &Env, target: &Address, delegator: &Address) {
        let key = DataKey::Delegators(target.clone());
        let mut list: soroban_sdk::Vec<Address> = env
            .storage()
            .persistent()
            .get(&key)
            .unwrap_or_else(|| soroban_sdk::Vec::new(env));
        // Avoid duplicates (re-delegation to same target after an undelegate).
        for existing in list.iter() {
            if existing == *delegator {
                return;
            }
        }
        list.push_back(delegator.clone());
        env.storage().persistent().set(&key, &list);
    }

    /// Remove `delegator` from the set of addresses that delegate to `target`.
    fn remove_delegator(env: &Env, target: &Address, delegator: &Address) {
        let key = DataKey::Delegators(target.clone());
        let list: soroban_sdk::Vec<Address> = match env.storage().persistent().get(&key) {
            Some(l) => l,
            None => return,
        };
        let mut new_list: soroban_sdk::Vec<Address> = soroban_sdk::Vec::new(env);
        for existing in list.iter() {
            if existing != *delegator {
                new_list.push_back(existing);
            }
        }
        if new_list.is_empty() {
            env.storage().persistent().remove(&key);
        } else {
            env.storage().persistent().set(&key, &new_list);
        }
    }
    /// Configure quorum basis points, minimum participation and voting period.
    ///
    /// Requires governance authorization.
    pub fn set_governance_policy(
        env: Env,
        quorum_bps: u32,
        min_participation: i128,
        voting_period: u64,
    ) -> Result<(), ForgeError> {
        if quorum_bps > 10_000 || min_participation < 0 || voting_period == 0 {
            return Err(ForgeError::InvalidInput);
        }
        let governance: Address = env
            .storage()
            .instance()
            .get(&DataKey::Governance)
            .unwrap_or_else(|| env.current_contract_address());
        governance.require_auth();

        let policy = GovernancePolicy {
            quorum_bps,
            min_participation,
            voting_period,
        };
        env.storage()
            .instance()
            .set(&DataKey::GovernancePolicy, &policy);
        events::policy_updated(&env, quorum_bps, min_participation, voting_period);
        Ok(())
    }

    /// Set or clear the optional guardian address. Requires governance authorization.
    pub fn set_guardian(env: Env, guardian: Option<Address>) -> Result<(), ForgeError> {
        let governance: Address = env
            .storage()
            .instance()
            .get(&DataKey::Governance)
            .unwrap_or_else(|| env.current_contract_address());
        governance.require_auth();

        let storage = env.storage().instance();
        match &guardian {
            Some(addr) => storage.set(&DataKey::Guardian, addr),
            None => storage.remove(&DataKey::Guardian),
        }
        events::guardian_updated(&env, guardian.as_ref());
        Ok(())
    }

    /// Return the currently configured guardian address, if any.
    pub fn get_guardian(env: Env) -> Option<Address> {
        env.storage().instance().get(&DataKey::Guardian)
    }

    /// Veto a succeeded, unexecuted proposal. Requires guardian authorization and
    /// forfeits any posted bond to the configured treasury.
    pub fn veto_proposal(env: Env, proposal_id: u64) -> Result<(), ForgeError> {
        let guardian: Address = env
            .storage()
            .instance()
            .get(&DataKey::Guardian)
            .ok_or(ForgeError::Unauthorized)?;
        guardian.require_auth();

        let key = DataKey::Proposal(proposal_id);
        let mut proposal = Self::get_proposal_impl(&env, proposal_id)?;
        if proposal.state != ProposalState::Succeeded {
            return Err(ForgeError::InvalidInput);
        }

        let mut bond_forfeited = false;
        let mut bond_token: Option<Address> = None;
        let mut bond_treasury: Option<Address> = None;
        let mut next_bond_held: Option<i128> = None;

        if proposal.bond_state == BondState::Posted && proposal.bond_amount > 0 {
            let bond = Self::bond_config_impl(&env)?;
            let next_held = Self::bond_held_after_release(&env, proposal.bond_amount)?;
            transfer_from_contract(&env, &bond.token, &bond.treasury, proposal.bond_amount)?;
            bond_forfeited = true;
            bond_token = Some(bond.token);
            bond_treasury = Some(bond.treasury);
            next_bond_held = Some(next_held);
        }

        proposal.state = ProposalState::Vetoed;
        if bond_forfeited {
            proposal.bond_state = BondState::Forfeited;
        }
        env.storage().persistent().set(&key, &proposal);
        bump_entry(&env, &key);
        if let Some(next_held) = next_bond_held {
            env.storage().instance().set(&DataKey::BondHeld, &next_held);
        }

        events::proposal_vetoed(&env, proposal_id, &guardian);
        if let (true, Some(token), Some(treasury)) = (bond_forfeited, bond_token, bond_treasury) {
            events::bond_released(
                &env,
                proposal_id,
                &token,
                proposal.bond_amount,
                &treasury,
                true,
            );
        }
        Ok(())
    }

    /// Read the active governance policy.
    pub fn get_governance_policy(env: Env) -> Result<GovernancePolicy, ForgeError> {
        Ok(env
            .storage()
            .instance()
            .get(&DataKey::GovernancePolicy)
            .unwrap_or(GovernancePolicy {
                quorum_bps: 0,
                min_participation: 0,
                voting_period: 0,
            }))
    }

    /// Read the snapshotted governance policy for a proposal.
    pub fn get_proposal_policy(env: Env, proposal_id: u64) -> Result<GovernancePolicy, ForgeError> {
        let proposal = Self::get_proposal_impl(&env, proposal_id)?;
        Ok(env
            .storage()
            .persistent()
            .get(&DataKey::ProposalPolicy(proposal_id))
            .unwrap_or(GovernancePolicy {
                quorum_bps: 0,
                min_participation: 0,
                voting_period: proposal.voting_ends,
            }))
    }

    /// Read the timestamp when voting starts for a proposal.
    pub fn get_voting_start(env: Env, proposal_id: u64) -> Result<u64, ForgeError> {
        let _proposal = Self::get_proposal_impl(&env, proposal_id)?;
        Ok(env
            .storage()
            .persistent()
            .get(&DataKey::VotingStart(proposal_id))
            .unwrap_or(0))
    }

    /// Configure or clear an optional supermajority approval threshold in basis points (5000..=10000).
    pub fn set_supermajority_threshold(
        env: Env,
        threshold_bps: Option<u32>,
    ) -> Result<(), ForgeError> {
        let governance: Address = env
            .storage()
            .instance()
            .get(&DataKey::Governance)
            .unwrap_or_else(|| env.current_contract_address());
        governance.require_auth();

        if let Some(bps) = threshold_bps {
            if !(5_000..=10_000).contains(&bps) {
                return Err(ForgeError::InvalidInput);
            }
            env.storage()
                .instance()
                .set(&DataKey::SupermajorityBps, &bps);
        } else {
            env.storage().instance().remove(&DataKey::SupermajorityBps);
        }

        events::supermajority_threshold_updated(&env, threshold_bps);
        Ok(())
    }

    /// Read the currently configured supermajority threshold in basis points, if set.
    pub fn get_supermajority_threshold(env: Env) -> Result<Option<u32>, ForgeError> {
        Ok(env
            .storage()
            .instance()
            .get::<DataKey, u32>(&DataKey::SupermajorityBps))
    }

    /// Propose a governance address change. The proposed address must accept
    /// before it can update governance policies.
    pub fn set_governance_address(env: Env, governance: Address) -> Result<(), ForgeError> {
        let current: Address = env
            .storage()
            .instance()
            .get(&DataKey::Governance)
            .unwrap_or_else(|| env.current_contract_address());
        current.require_auth();
        env.storage()
            .instance()
            .set(&DataKey::PendingGovernance, &governance);
        events::governance_change_proposed(&env, &current, &governance);
        Ok(())
    }

    /// Configure the maximum number of open proposals per proposer.
    /// Passing `None` restores the default unlimited behavior.
    pub fn set_max_open_proposals(env: Env, maximum: Option<u32>) -> Result<(), ForgeError> {
        let governance: Address = env
            .storage()
            .instance()
            .get(&DataKey::Governance)
            .unwrap_or_else(|| env.current_contract_address());
        governance.require_auth();
        match maximum {
            Some(maximum) => env
                .storage()
                .instance()
                .set(&DataKey::MaxOpenProposals, &maximum),
            None => env.storage().instance().remove(&DataKey::MaxOpenProposals),
        }
        Ok(())
    }

    /// Read the configured maximum; an absent setting means unlimited.
    pub fn get_max_open_proposals(env: Env) -> Option<u32> {
        env.storage().instance().get(&DataKey::MaxOpenProposals)
    }

    /// Return a read-only summary of token, governance address, policy, and bond config.
    ///
    /// Does not extend storage TTL or mutate contract state.
    pub fn get_config_summary(env: Env) -> GovernanceConfigSummary {
        let instance = env.storage().instance();
        let governance_token: Option<Address> = instance.get(&DataKey::GovernanceToken);
        let governance: Option<Address> = instance.get(&DataKey::Governance);
        let policy: GovernancePolicy =
            instance
                .get(&DataKey::GovernancePolicy)
                .unwrap_or(GovernancePolicy {
                    quorum_bps: 0,
                    min_participation: 0,
                    voting_period: 0,
                });
        let (bond_configured, bond_token, bond_amount, bond_treasury) =
            match Self::bond_config_impl(&env) {
                Ok(cfg) => (true, Some(cfg.token), cfg.amount, Some(cfg.treasury)),
                Err(_) => (false, None, 0, None),
            };

        GovernanceConfigSummary {
            governance_token,
            governance,
            policy,
            bond_configured,
            bond_token,
            bond_amount,
            bond_treasury,
        }
    }

    /// Accept a pending governance address change.
    ///
    /// Only the exact proposed address can accept. The active address remains
    /// unchanged until this call succeeds.
    pub fn accept_governance_address(env: Env, governance: Address) -> Result<(), ForgeError> {
        let proposed: Address = env
            .storage()
            .instance()
            .get(&DataKey::PendingGovernance)
            .ok_or(ForgeError::NotFound)?;
        if governance != proposed {
            return Err(ForgeError::Unauthorized);
        }
        governance.require_auth();
        let current: Address = env
            .storage()
            .instance()
            .get(&DataKey::Governance)
            .unwrap_or_else(|| env.current_contract_address());
        env.storage()
            .instance()
            .set(&DataKey::Governance, &governance);
        env.storage().instance().remove(&DataKey::PendingGovernance);
        events::governance_change_accepted(&env, &current, &governance);
        Ok(())
    }

    /// Cancel a pending governance address change. Only current governance
    /// may cancel it.
    pub fn cancel_governance_address_change(env: Env) -> Result<(), ForgeError> {
        let current: Address = env
            .storage()
            .instance()
            .get(&DataKey::Governance)
            .unwrap_or_else(|| env.current_contract_address());
        current.require_auth();
        let proposed: Address = env
            .storage()
            .instance()
            .get(&DataKey::PendingGovernance)
            .ok_or(ForgeError::NotFound)?;
        env.storage().instance().remove(&DataKey::PendingGovernance);
        events::governance_change_cancelled(&env, &current, &proposed);
        Ok(())
    }

    /// Read the currently proposed governance address, if any.
    pub fn get_pending_governance_address(env: Env) -> Option<Address> {
        env.storage().instance().get(&DataKey::PendingGovernance)
    }

    pub fn set_min_proposer_voting_power(env: Env, minimum: i128) -> Result<(), ForgeError> {
        if minimum < 0 {
            return Err(ForgeError::InvalidInput);
        }
        let governance: Address = env
            .storage()
            .instance()
            .get(&DataKey::Governance)
            .unwrap_or_else(|| env.current_contract_address());
        governance.require_auth();
        env.storage()
            .instance()
            .set(&DataKey::MinProposerVotingPower, &minimum);
        Ok(())
    }

    pub fn get_min_proposer_voting_power(env: Env) -> i128 {
        env.storage()
            .instance()
            .get(&DataKey::MinProposerVotingPower)
            .unwrap_or(0)
    }

    pub fn set_vote_reason(
        env: Env,
        proposal_id: u64,
        voter: Address,
        reason_hash: BytesN<32>,
    ) -> Result<(), ForgeError> {
        let _proposal = Self::get_proposal_impl(&env, proposal_id)?;
        voter.require_auth();
        let vote_key = DataKey::Vote(proposal_id, voter.clone());
        if !vote_data_has(&env, &vote_key) {
            return Err(ForgeError::InvalidInput);
        }
        let key = DataKey::VoteReason(proposal_id, voter.clone());
        env.storage().persistent().set(&key, &reason_hash);
        bump_entry(&env, &key);
        events::vote_reason_set(&env, proposal_id, &voter, &reason_hash);
        Ok(())
    }

    pub fn get_vote_reason(env: Env, proposal_id: u64, voter: Address) -> Option<BytesN<32>> {
        let key = DataKey::VoteReason(proposal_id, voter);
        env.storage().persistent().get(&key)
    }

    pub fn set_execution_grace_period(env: Env, grace_seconds: u64) -> Result<(), ForgeError> {
        let governance: Address = env
            .storage()
            .instance()
            .get(&DataKey::Governance)
            .unwrap_or_else(|| env.current_contract_address());
        governance.require_auth();
        env.storage()
            .instance()
            .set(&DataKey::ExecutionGracePeriod, &grace_seconds);
        Ok(())
    }

    /// Settle a succeeded proposal whose execution grace period has passed.
    pub fn expire_proposal(env: Env, proposal_id: u64) -> Result<(), ForgeError> {
        let mut proposal = Self::get_proposal_impl(&env, proposal_id)?;
        let grace: u64 = env
            .storage()
            .persistent()
            .get(&DataKey::ProposalExecutionGrace(proposal_id))
            .unwrap_or(0);
        if proposal.state != ProposalState::Succeeded || grace == 0 {
            return Err(ForgeError::InvalidInput);
        }
        let succeeded_at: u64 = env
            .storage()
            .persistent()
            .get(&DataKey::SucceededAt(proposal_id))
            .unwrap_or(proposal.voting_ends);
        // An overflowing deadline is treated as expired, matching `execute`.
        if let Some(expires_at) = succeeded_at.checked_add(grace) {
            if env.ledger().timestamp() <= expires_at {
                return Err(ForgeError::InvalidInput);
            }
        }

        let bond = Self::bond_config_impl(&env)?;
        let next_held = Self::bond_held_after_release(&env, proposal.bond_amount)?;
        transfer_from_contract(&env, &bond.token, &bond.treasury, proposal.bond_amount)?;

        proposal.state = ProposalState::Expired;
        proposal.bond_state = BondState::Forfeited;
        let key = DataKey::Proposal(proposal_id);
        env.storage().persistent().set(&key, &proposal);
        bump_entry(&env, &key);
        env.storage().instance().set(&DataKey::BondHeld, &next_held);
        // The open-proposal slot was already freed when the proposal succeeded.
        events::finalised(
            &env,
            proposal_id,
            proposal.state.clone(),
            proposal.for_votes,
            proposal.against_votes,
        );
        events::bond_released(
            &env,
            proposal_id,
            &bond.token,
            proposal.bond_amount,
            &bond.treasury,
            true,
        );
        Ok(())
    }

    pub fn get_execution_grace_period(env: Env) -> u64 {
        env.storage()
            .instance()
            .get(&DataKey::ExecutionGracePeriod)
            .unwrap_or(0)
    }
}

/// Move `amount` of `token` from `from` into this contract.
///
/// The proposer's `require_auth` on `propose` covers the nested token
/// authorization; no separate allowance is needed for a `transfer` pull when
/// the holder authorizes the invocation.
///
/// Token failures are bucketed into [`ForgeError::TokenTransferFailed`]
/// rather than forwarded: a client receiving `Error(Contract, #N)` cannot
/// know whether `N` came from the token or this contract, and forwarding the
/// raw discriminant invites silent misinterpretation. The root cause remains
/// visible in the transaction's diagnostic events. Copied from
/// `crates/escrow/src/lib.rs::transfer_to_contract`.
fn transfer_to_contract(
    env: &Env,
    token: &Address,
    from: &Address,
    amount: i128,
) -> Result<(), ForgeError> {
    match token::TokenClient::new(env, token).try_transfer(
        from,
        env.current_contract_address(),
        &amount,
    ) {
        Ok(Ok(())) => Ok(()),
        // Token returned a typed error (insufficient balance, missing
        // trustline, custom token logic) or the host aborted (most
        // commonly an undeployed token address). The raw discriminant is
        // intentionally discarded — see the bucketing note above.
        _ => Err(ForgeError::TokenTransferFailed),
    }
}

/// Move `amount` of `token` from this contract to `to` (bond refund or
/// forfeit). Same bucketing rule as [`transfer_to_contract`].
fn transfer_from_contract(
    env: &Env,
    token: &Address,
    to: &Address,
    amount: i128,
) -> Result<(), ForgeError> {
    match token::TokenClient::new(env, token).try_transfer(
        &env.current_contract_address(),
        to,
        &amount,
    ) {
        Ok(Ok(())) => Ok(()),
        _ => Err(ForgeError::TokenTransferFailed),
    }
}

/// Lifecycle events emitted by the DAO governance contract.
mod events {
    use super::*;

    #[contractevent]
    pub struct GovernanceChangeProposed {
        #[topic]
        pub current: Address,
        pub proposed: Address,
    }

    #[contractevent]
    pub struct GovernanceChangeAccepted {
        #[topic]
        pub previous: Address,
        pub current: Address,
    }

    #[contractevent]
    pub struct GovernanceChangeCancelled {
        #[topic]
        pub current: Address,
        pub cancelled: Address,
    }

    pub fn governance_change_proposed(env: &Env, current: &Address, proposed: &Address) {
        GovernanceChangeProposed {
            current: current.clone(),
            proposed: proposed.clone(),
        }
        .publish(env);
    }

    pub fn governance_change_accepted(env: &Env, previous: &Address, current: &Address) {
        GovernanceChangeAccepted {
            previous: previous.clone(),
            current: current.clone(),
        }
        .publish(env);
    }

    pub fn governance_change_cancelled(env: &Env, current: &Address, cancelled: &Address) {
        GovernanceChangeCancelled {
            current: current.clone(),
            cancelled: cancelled.clone(),
        }
        .publish(env);
    }

    #[contractevent]
    pub struct Proposed {
        #[topic]
        pub proposal_id: u64,
        pub data: Proposal,
    }

    #[contractevent]
    pub struct VoteCast {
        #[topic]
        pub proposal_id: u64,
        pub voter: Address,
        pub support: bool,
        pub weight: i128,
    }

    /// A voter revised the direction of an already-cast vote while the
    /// proposal was still active and within the voting deadline.
    #[contractevent]
    pub struct VoteRevised {
        #[topic]
        pub proposal_id: u64,
        pub voter: Address,
        pub new_support: bool,
        pub weight: i128,
    }

    #[contractevent]
    pub struct Finalised {
        #[topic]
        pub proposal_id: u64,
        pub state: ProposalState,
        pub for_votes: i128,
        pub against_votes: i128,
    }

    /// A bond entered custody with the proposal's creation.
    #[contractevent]
    pub struct BondPosted {
        #[topic]
        pub proposal_id: u64,
        pub token: Address,
        pub amount: i128,
    }

    /// A bond left custody on a terminal transition: back to the proposer
    /// (`forfeited == false`) or to the treasury (`forfeited == true`).
    #[contractevent]
    pub struct BondReleased {
        #[topic]
        pub proposal_id: u64,
        pub token: Address,
        pub amount: i128,
        pub to: Address,
        pub forfeited: bool,
    }

    /// A voter abstained, either as a first vote or by revising one. Kept
    /// apart from `VoteCast`, whose `support` flag cannot express abstaining.
    #[contractevent]
    pub struct VoteAbstained {
        #[topic]
        pub proposal_id: u64,
        #[topic]
        pub voter: Address,
        pub weight: i128,
    }

    pub fn vote_abstained(env: &Env, proposal_id: u64, voter: &Address, weight: i128) {
        VoteAbstained {
            proposal_id,
            voter: voter.clone(),
            weight,
        }
        .publish(env);
    }

    #[contractevent]
    pub struct VoteReason {
        #[topic]
        pub proposal_id: u64,
        #[topic]
        pub voter: Address,
        pub reason_hash: BytesN<32>,
    }

    pub fn proposed(env: &Env, proposal: &Proposal) {
        Proposed {
            proposal_id: proposal.proposal_id,
            data: proposal.clone(),
        }
        .publish(env);
    }

    pub fn vote_cast(env: &Env, proposal_id: u64, voter: &Address, support: bool, weight: i128) {
        VoteCast {
            proposal_id,
            voter: voter.clone(),
            support,
            weight,
        }
        .publish(env);
    }

    pub fn vote_revised(
        env: &Env,
        proposal_id: u64,
        voter: &Address,
        new_support: bool,
        weight: i128,
    ) {
        VoteRevised {
            proposal_id,
            voter: voter.clone(),
            new_support,
            weight,
        }
        .publish(env);
    }

    pub fn finalised(
        env: &Env,
        proposal_id: u64,
        state: ProposalState,
        for_votes: i128,
        against_votes: i128,
    ) {
        Finalised {
            proposal_id,
            state,
            for_votes,
            against_votes,
        }
        .publish(env);
    }

    pub fn bond_posted(env: &Env, proposal_id: u64, token: &Address, amount: i128) {
        BondPosted {
            proposal_id,
            token: token.clone(),
            amount,
        }
        .publish(env);
    }

    pub fn bond_released(
        env: &Env,
        proposal_id: u64,
        token: &Address,
        amount: i128,
        to: &Address,
        forfeited: bool,
    ) {
        BondReleased {
            proposal_id,
            token: token.clone(),
            amount,
            to: to.clone(),
            forfeited,
        }
        .publish(env);
    }

    #[contractevent]
    pub struct GuardianUpdated {
        pub guardian: Option<Address>,
    }

    pub fn guardian_updated(env: &Env, guardian: Option<&Address>) {
        GuardianUpdated {
            guardian: guardian.cloned(),
        }
        .publish(env);
    }

    #[contractevent]
    pub struct ProposalVetoed {
        #[topic]
        pub proposal_id: u64,
        pub guardian: Address,
    }

    pub fn proposal_vetoed(env: &Env, proposal_id: u64, guardian: &Address) {
        ProposalVetoed {
            proposal_id,
            guardian: guardian.clone(),
        }
        .publish(env);
    }

    pub fn vote_reason_set(env: &Env, proposal_id: u64, voter: &Address, reason_hash: &BytesN<32>) {
        VoteReason {
            proposal_id,
            voter: voter.clone(),
            reason_hash: reason_hash.clone(),
        }
        .publish(env);
    }

    /// Emitted when `from` delegates to `to`.
    #[contractevent]
    pub struct Delegated {
        #[topic]
        pub from: Address,
        pub to: Address,
    }

    /// Emitted when `from` removes its active delegation.
    #[contractevent]
    pub struct Undelegated {
        #[topic]
        pub from: Address,
    }

    pub fn delegated(env: &Env, from: &Address, to: &Address) {
        Delegated {
            from: from.clone(),
            to: to.clone(),
        }
        .publish(env);
    }

    pub fn undelegated(env: &Env, from: &Address) {
        Undelegated { from: from.clone() }.publish(env);
    }

    /// Emitted when a proposal is created and its snapshot ledger is fixed.
    #[contractevent]
    pub struct SnapshotRecorded {
        #[topic]
        pub proposal_id: u64,
        pub snapshot_ledger: u32,
    }

    pub fn snapshot_recorded(env: &Env, proposal_id: u64, snapshot_ledger: u32) {
        SnapshotRecorded {
            proposal_id,
            snapshot_ledger,
        }
        .publish(env);
    }

    /// Emitted when `account` locks governance tokens as voting weight.
    #[contractevent]
    pub struct VotesDeposited {
        #[topic]
        pub account: Address,
        pub amount: i128,
        pub balance: i128,
    }

    pub fn votes_deposited(env: &Env, account: &Address, amount: i128, balance: i128) {
        VotesDeposited {
            account: account.clone(),
            amount,
            balance,
        }
        .publish(env);
    }

    /// Emitted when `account` takes locked governance tokens back.
    #[contractevent]
    pub struct VotesWithdrawn {
        #[topic]
        pub account: Address,
        pub amount: i128,
        pub balance: i128,
    }

    pub fn votes_withdrawn(env: &Env, account: &Address, amount: i128, balance: i128) {
        VotesWithdrawn {
            account: account.clone(),
            amount,
            balance,
        }
        .publish(env);
    }

    #[contractevent]
    pub struct PolicyUpdated {
        pub quorum_bps: u32,
        pub min_participation: i128,
        pub voting_period: u64,
    }

    pub fn policy_updated(env: &Env, quorum_bps: u32, min_participation: i128, voting_period: u64) {
        PolicyUpdated {
            quorum_bps,
            min_participation,
            voting_period,
        }
        .publish(env);
    }

    #[contractevent]
    pub struct SupermajorityThresholdUpdated {
        pub threshold_bps: Option<u32>,
    }

    pub fn supermajority_threshold_updated(env: &Env, threshold_bps: Option<u32>) {
        SupermajorityThresholdUpdated { threshold_bps }.publish(env);
    }
}

#[cfg(test)]
mod lifecycle_props;

#[cfg(test)]
mod resource_report;

#[cfg(test)]
mod delegation_tests;
#[cfg(test)]
mod vote_storage_tests;

#[cfg(test)]
mod participation_and_grace_tests;

#[cfg(test)]
mod tests {
    use super::*;

    use soroban_forge_test_utils::{FailureSchedule, MockTarget, MockTargetClient, TestAccounts};
    use soroban_sdk::events::Event as _;
    use soroban_sdk::testutils::{
        storage::Instance as _, storage::Persistent as _, Address as _, Events as _, Ledger as _,
    };

    use soroban_sdk::token::{Client as TokenClient, StellarAssetClient};
    use soroban_sdk::{Bytes, Env};

    const START: u64 = 1_000_000;
    const DURATION: u64 = 86_400;
    /// The bond amount every fixture configures.
    const BOND: i128 = 100;
    /// Starting balance minted to each account that proposes in a test.
    const FUNDS: i128 = 10_000;

    /// Fresh env with a real Stellar Asset Contract and a configured bond:
    /// mocked auths, the DAO contract, a `BOND` bond (treasury =
    /// `accounts.deployer`), and four funded proposer accounts. No target
    /// and no proposal — the test registers its own.
    ///
    /// Returns `(env, token, token_client, contract_id, client, accounts)`.
    macro_rules! bonded_env {
        () => {{
            let env = Env::default();
            env.mock_all_auths();
            env.ledger().set_timestamp(START);

            let admin = Address::generate(&env);
            let sac = env.register_stellar_asset_contract_v2(admin);
            let token = sac.address();
            let token_admin = StellarAssetClient::new(&env, &token);
            let token_client = TokenClient::new(&env, &token);

            let contract_id = env.register(DaoGovernance, (&Address::generate(&env),));
            let client = SorobanForgeDaoGovernanceClient::new(&env, &contract_id);
            let accounts = TestAccounts::generate(&env);
            client.initialize(&token);
            client.configure_bond(&token, &BOND, &accounts.deployer);
            for who in [
                &accounts.user1,
                &accounts.user2,
                &accounts.user3,
                &accounts.validator,
            ] {
                token_admin.mint(who, &FUNDS);
                crate::vote_fixtures::lock_votes(&client, who);
            }
            env.ledger().with_mut(|l| l.sequence_number += 1);
            (env, token, token_client, contract_id, client, accounts)
        }};
    }

    /// [`bonded_env!`] plus a registered mock target.
    ///
    /// Returns `(env, token, token_client, contract_id, client, accounts,
    /// target_id)`.
    macro_rules! fresh_bond {
        () => {{
            let (env, token, token_client, contract_id, client, accounts) = bonded_env!();
            let target_id = env.register(MockTarget, ());
            (
                env,
                token,
                token_client,
                contract_id,
                client,
                accounts,
                target_id,
            )
        }};
    }

    /// The default fixture: [`fresh_bond!`] plus a pending proposal from
    /// `user1`. Returns `(env, client, accounts, proposal_id, target_id)` —
    /// the shape the lifecycle suite was written against; token handles are
    /// available from [`fresh_bond!`] for custody assertions.
    macro_rules! setup {
        () => {{
            let (env, _token, _token_client, _contract_id, client, accounts, target_id) =
                fresh_bond!();
            let proposal_id = client.propose(
                &accounts.user1,
                &target_id,
                &payload(&env),
                &DURATION,
                &soroban_sdk::Vec::new(&env),
                &None,
            );
            (env, client, accounts, proposal_id, target_id)
        }};
    }

    /// A registered contract with **no** bond configuration, for the
    /// configuration entrypoint and its rejection paths.
    ///
    /// Returns `(env, client, accounts, target_id)`.
    macro_rules! unbonded {
        () => {{
            let env = Env::default();
            env.mock_all_auths();
            env.ledger().set_timestamp(START);
            let contract_id = env.register(DaoGovernance, (&Address::generate(&env),));
            let client = SorobanForgeDaoGovernanceClient::new(&env, &contract_id);
            let accounts = TestAccounts::generate(&env);
            let target_id = env.register(MockTarget, ());
            (env, client, accounts, target_id)
        }};
    }

    fn payload(env: &Env) -> Bytes {
        Bytes::from_array(env, &[0xC0, 0xDE, 0x00, 0xFF])
    }

    /// Read the contract's internal custody total (in-crate access to the
    /// instance key; the public invariant check is the token balance).
    fn bond_held(env: &Env, contract_id: &Address) -> i128 {
        env.as_contract(contract_id, || {
            env.storage()
                .instance()
                .get(&DataKey::BondHeld)
                .unwrap_or(0)
        })
    }

    /// Overwrite the custody total so a test can reach an i128 boundary the
    /// happy path cannot (used by the arithmetic-boundary tests).
    fn set_bond_held(env: &Env, contract_id: &Address, value: i128) {
        env.as_contract(contract_id, || {
            env.storage().instance().set(&DataKey::BondHeld, &value);
        });
    }

    /// Overwrite a proposal's recorded `bond_amount` so a test can force a
    /// refund to exceed custody (used by the failed-refund test).
    fn tamper_bond_amount(env: &Env, contract_id: &Address, proposal_id: u64, amount: i128) {
        env.as_contract(contract_id, || {
            let mut proposal: Proposal = env
                .storage()
                .persistent()
                .get(&DataKey::Proposal(proposal_id))
                .expect("proposal exists");
            proposal.bond_amount = amount;
            env.storage()
                .persistent()
                .set(&DataKey::Proposal(proposal_id), &proposal);
        });
    }

    /// The contract's own events from the most recent invocation, with the
    /// bond token's `transfer` events filtered out (the SAC emits its own).
    fn dao_events(
        env: &Env,
        contract_id: &Address,
    ) -> std::vec::Vec<soroban_sdk::xdr::ContractEvent> {
        env.events()
            .all()
            .filter_by_contract(contract_id)
            .events()
            .to_vec()
    }

    /// The most recent invocation must have moved `amount` of the bond token
    /// from `from` to `to`: the SAC's own `transfer` event is the on-chain
    /// evidence that custody actually changed hands.
    fn assert_transfer_event(env: &Env, from: &Address, to: &Address, amount: i128) {
        use soroban_sdk::xdr::{ContractEventBody, ScVal};

        let all = env.events().all();
        let events = all.events();
        let transfer_topic = ScVal::Symbol("transfer".try_into().unwrap());
        let transfers: std::vec::Vec<_> = events
            .iter()
            .filter(|event| {
                matches!(
                    &event.body,
                    ContractEventBody::V0(body) if body.topics.first() == Some(&transfer_topic)
                )
            })
            .collect();
        assert_eq!(
            transfers.len(),
            1,
            "expected exactly one SAC transfer event"
        );
        let event = transfers[0];
        let ContractEventBody::V0(body) = &event.body;
        assert_eq!(body.topics.get(1).unwrap(), &ScVal::from(from));
        assert_eq!(body.topics.get(2).unwrap(), &ScVal::from(to));
        assert_eq!(
            body.data,
            ScVal::I128(soroban_sdk::xdr::Int128Parts {
                hi: (amount >> 64) as i64,
                lo: amount as u64,
            })
        );
    }

    /// The contract's `bond_released` event from the most recent invocation
    /// must be keyed by `proposal_id` and carry the full settlement payload:
    /// token, amount, recipient and the forfeited flag (an ScMap data field).
    #[allow(clippy::too_many_arguments)]
    fn assert_bond_released(
        env: &Env,
        contract_id: &Address,
        proposal_id: u64,
        token: &Address,
        amount: i128,
        to: &Address,
        forfeited: bool,
    ) {
        use soroban_sdk::xdr::{ContractEventBody, ScVal};

        let released = ScVal::Symbol("bond_released".try_into().unwrap());
        let id = ScVal::U64(proposal_id);
        let events = dao_events(env, contract_id);
        let found: std::vec::Vec<_> = events
            .iter()
            .filter(|event| {
                matches!(
                    &event.body,
                    ContractEventBody::V0(body)
                        if body.topics.first() == Some(&released)
                            && body.topics.get(1) == Some(&id)
                )
            })
            .collect();
        assert_eq!(
            found.len(),
            1,
            "one bond_released event for proposal {proposal_id}"
        );
        let event = found[0];
        let ContractEventBody::V0(body) = &event.body;
        let ScVal::Map(Some(map)) = &body.data else {
            panic!("bond_released data is an ScMap");
        };
        let get = |key: &str| {
            map.iter()
                .find(|entry| entry.key == ScVal::Symbol(key.try_into().unwrap()))
                .map(|entry| entry.val.clone())
                .unwrap_or_else(|| panic!("missing {key}"))
        };
        assert_eq!(get("token"), ScVal::from(token));
        assert_eq!(
            get("amount"),
            ScVal::I128(soroban_sdk::xdr::Int128Parts {
                hi: (amount >> 64) as i64,
                lo: amount as u64,
            })
        );
        assert_eq!(get("to"), ScVal::from(to));
        assert_eq!(get("forfeited"), ScVal::Bool(forfeited));
    }

    #[contract]
    pub struct AuthCheckingTarget;

    #[contractimpl]
    impl AuthCheckingTarget {
        pub fn execute(env: Env, _payload: Bytes) {
            // A target's own authorization requirement is not implicitly
            // satisfied by the DAO's cross-contract invocation.
            let caller = env.current_contract_address();
            caller.require_auth();
        }
    }

    #[test]
    fn propose_succeeds_and_is_active() {
        let (env, client, accounts, proposal_id, target_id) = setup!();
        let proposal = client.get_proposal(&proposal_id);
        assert_eq!(proposal.proposer, accounts.user1);
        assert_eq!(proposal.target, target_id);
        assert_eq!(proposal.action, payload(&env));
        assert_eq!(proposal.state, ProposalState::Active);
        assert_eq!(proposal.for_votes, 0);
        assert_eq!(proposal.against_votes, 0);
    }

    #[test]
    fn propose_assigns_distinct_ids() {
        let (env, client, accounts, _id, target_id) = setup!();
        let id2 = client.propose(
            &accounts.user2,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        let id3 = client.propose(
            &accounts.user3,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        assert_ne!(id2, id3);
    }

    #[test]
    fn propose_rejects_zero_duration() {
        let (env, client, accounts, _id, target_id) = setup!();
        let err = client
            .try_propose(
                &accounts.user1,
                &target_id,
                &payload(&env),
                &0_u64,
                &soroban_sdk::Vec::new(&env),
                &None,
            )
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::InvalidInput);
    }

    #[test]
    fn propose_rejects_self_unknown_and_consumed_dependencies() {
        let (env, client, accounts, first, target) = setup!();
        let self_ref = soroban_sdk::vec![&env, first + 1];
        assert_eq!(
            client
                .try_propose(
                    &accounts.user2,
                    &target,
                    &payload(&env),
                    &DURATION,
                    &self_ref,
                    &None
                )
                .unwrap_err()
                .unwrap(),
            ForgeError::InvalidInput
        );
        let unknown = soroban_sdk::vec![&env, first + 100];
        assert_eq!(
            client
                .try_propose(
                    &accounts.user2,
                    &target,
                    &payload(&env),
                    &DURATION,
                    &unknown,
                    &None
                )
                .unwrap_err()
                .unwrap(),
            ForgeError::NotFound
        );
        client.cancel_proposal(&first, &accounts.user1);
        let consumed = soroban_sdk::vec![&env, first];
        assert_eq!(
            client
                .try_propose(
                    &accounts.user2,
                    &target,
                    &payload(&env),
                    &DURATION,
                    &consumed,
                    &None
                )
                .unwrap_err()
                .unwrap(),
            ForgeError::InvalidInput
        );

        let executed = client.propose(
            &accounts.user2,
            &target,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.vote(&executed, &accounts.user3, &true);
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&executed);
        client.execute(&executed);
        let consumed = soroban_sdk::vec![&env, executed];
        assert_eq!(
            client
                .try_propose(
                    &accounts.user3,
                    &target,
                    &payload(&env),
                    &DURATION,
                    &consumed,
                    &None
                )
                .unwrap_err()
                .unwrap(),
            ForgeError::InvalidInput
        );
    }

    #[test]
    fn propose_rejects_cycle_using_iterative_dependency_walk() {
        let (env, _token, _tc, contract_id, client, accounts) = bonded_env!();
        let target = env.register(MockTarget, ());
        let first = client.propose(
            &accounts.user1,
            &target,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        let second = client.propose(
            &accounts.user2,
            &target,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        // Simulate malformed stored edges forming candidate -> #1 -> #2 ->
        // candidate. Normal calls cannot create forward edges because
        // unknown ids are rejected; this exercises a length-three cycle.
        let mut first_record = client.get_proposal(&first);
        first_record.requires = soroban_sdk::vec![&env, second];
        let mut second_record = client.get_proposal(&second);
        second_record.requires = soroban_sdk::vec![&env, second + 1];
        env.as_contract(&contract_id, || {
            env.storage()
                .persistent()
                .set(&DataKey::Proposal(first), &first_record);
            env.storage()
                .persistent()
                .set(&DataKey::Proposal(second), &second_record);
        });
        let edge = soroban_sdk::vec![&env, first];
        assert_eq!(
            client
                .try_propose(
                    &accounts.user2,
                    &target,
                    &payload(&env),
                    &DURATION,
                    &edge,
                    &None
                )
                .unwrap_err()
                .unwrap(),
            ForgeError::InvalidInput
        );
    }

    #[test]
    fn propose_rejects_deep_cycle_and_self_reference_deterministically() {
        let (env, _token, _tc, contract_id, client, accounts) = bonded_env!();
        let target = env.register(MockTarget, ());
        let a = client.propose(
            &accounts.user1,
            &target,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        let b = client.propose(
            &accounts.user2,
            &target,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        let c = client.propose(
            &accounts.user3,
            &target,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        let d = client.propose(
            &accounts.validator,
            &target,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        let candidate = d + 1;

        env.as_contract(&contract_id, || {
            for (id, requires) in [
                (a, soroban_sdk::vec![&env, b]),
                (b, soroban_sdk::vec![&env, c]),
                (c, soroban_sdk::vec![&env, d]),
                (d, soroban_sdk::vec![&env, candidate]),
            ] {
                let mut record: Proposal = env
                    .storage()
                    .persistent()
                    .get(&DataKey::Proposal(id))
                    .unwrap();
                record.requires = requires;
                env.storage()
                    .persistent()
                    .set(&DataKey::Proposal(id), &record);
            }
        });

        let edge = soroban_sdk::vec![&env, a];
        assert_eq!(
            client
                .try_propose(
                    &accounts.user1,
                    &target,
                    &payload(&env),
                    &DURATION,
                    &edge,
                    &None
                )
                .unwrap_err()
                .unwrap(),
            ForgeError::InvalidInput
        );

        let self_reference = soroban_sdk::vec![&env, candidate];
        assert_eq!(
            client
                .try_propose(
                    &accounts.user1,
                    &target,
                    &payload(&env),
                    &DURATION,
                    &self_reference,
                    &None
                )
                .unwrap_err()
                .unwrap(),
            ForgeError::InvalidInput
        );
    }

    #[test]
    fn diamond_dependencies_execute_in_topological_order() {
        let (env, client, accounts, a, target) = setup!();
        let b = client.propose(
            &accounts.user2,
            &target,
            &payload(&env),
            &DURATION,
            &soroban_sdk::vec![&env, a],
            &None,
        );
        let c = client.propose(
            &accounts.user3,
            &target,
            &payload(&env),
            &DURATION,
            &soroban_sdk::vec![&env, a],
            &None,
        );
        let d = client.propose(
            &accounts.validator,
            &target,
            &payload(&env),
            &DURATION,
            &soroban_sdk::vec![&env, b, c],
            &None,
        );
        for id in [a, b, c, d] {
            client.vote(&id, &accounts.user2, &true);
        }
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&d);
        assert_eq!(
            client.try_execute(&d).unwrap_err().unwrap(),
            ForgeError::DeadlineReached
        );
        client.execute(&a);
        client.execute(&a);
        client.execute(&b);
        client.execute(&b);
        client.execute(&c);
        client.execute(&c);
        client.execute(&d);
        assert_eq!(client.get_proposal(&d).state, ProposalState::Executed);
    }

    #[test]
    fn defeated_dependency_blocks_only_its_dependents() {
        let (env, client, accounts, dependency, target) = setup!();
        let blocked = client.propose(
            &accounts.user2,
            &target,
            &payload(&env),
            &DURATION,
            &soroban_sdk::vec![&env, dependency],
            &None,
        );
        let independent = client.propose(
            &accounts.user3,
            &target,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.vote(&dependency, &accounts.user2, &false);
        client.vote(&blocked, &accounts.user3, &true);
        client.vote(&independent, &accounts.user1, &true);
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&dependency);
        client.execute(&blocked);
        client.execute(&independent);
        client.execute(&independent);
        assert_eq!(
            client.try_execute(&blocked).unwrap_err().unwrap(),
            ForgeError::ContractInvocationFailed
        );
        assert_eq!(
            client.get_proposal(&blocked).state,
            ProposalState::Succeeded
        );
        assert_eq!(
            client.get_proposal(&independent).state,
            ProposalState::Executed
        );
    }

    #[test]
    fn dependency_guard_orders_execution_and_keeps_failed_state_untouched() {
        let (env, client, accounts, dependency, target) = setup!();
        let requires = soroban_sdk::vec![&env, dependency];
        let consumer = client.propose(
            &accounts.user2,
            &target,
            &payload(&env),
            &DURATION,
            &requires,
            &None,
        );
        assert_eq!(client.get_dependencies(&consumer).requires, requires);
        client.vote(&dependency, &accounts.user2, &true);
        client.vote(&consumer, &accounts.user3, &true);
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&consumer); // vote finalisation is allowed while waiting
        assert_eq!(
            client.get_proposal(&consumer).state,
            ProposalState::Succeeded
        );
        assert_eq!(
            client.try_execute(&consumer).unwrap_err().unwrap(),
            ForgeError::DeadlineReached
        );
        assert_eq!(
            client.get_proposal(&consumer).state,
            ProposalState::Succeeded
        );
        client.execute(&dependency);
        client.execute(&dependency);
        client.execute(&consumer);
        assert_eq!(
            client.get_proposal(&consumer).state,
            ProposalState::Executed
        );
    }

    #[test]
    fn cancelled_dependency_permanently_blocks_succeeded_consumer() {
        let (env, client, accounts, dependency, target) = setup!();
        let requires = soroban_sdk::vec![&env, dependency];
        let consumer = client.propose(
            &accounts.user2,
            &target,
            &payload(&env),
            &DURATION,
            &requires,
            &None,
        );
        client.cancel_proposal(&dependency, &accounts.user1);
        client.vote(&consumer, &accounts.user3, &true);
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&consumer);
        assert_eq!(
            client.get_proposal(&consumer).state,
            ProposalState::Succeeded
        );
        assert_eq!(
            client.try_execute(&consumer).unwrap_err().unwrap(),
            ForgeError::ContractInvocationFailed
        );
        assert_eq!(
            client.get_proposal(&consumer).state,
            ProposalState::Succeeded
        );
    }

    #[test]
    fn executed_conflict_blocks_dispatch() {
        let (env, client, accounts, first, target) = setup!();
        let consumer = client.propose(
            &accounts.user2,
            &target,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &Some(first),
        );
        client.vote(&first, &accounts.user2, &true);
        client.vote(&consumer, &accounts.user3, &true);
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&consumer);
        assert_eq!(
            client.get_proposal(&consumer).state,
            ProposalState::Succeeded
        );
        client.execute(&first);
        client.execute(&first);
        assert_eq!(
            client.try_execute(&consumer).unwrap_err().unwrap(),
            ForgeError::InvalidInput
        );
        assert_eq!(
            client.get_proposal(&consumer).state,
            ProposalState::Succeeded
        );
    }

    #[test]
    fn vote_records_support() {
        let (_env, client, accounts, proposal_id, _target_id) = setup!();
        client.vote(&proposal_id, &accounts.user2, &true);
        let proposal = client.get_proposal(&proposal_id);
        assert_eq!(proposal.for_votes, FUNDS);
        assert_eq!(proposal.against_votes, 0);
    }

    #[test]
    fn vote_records_against() {
        let (_env, client, accounts, proposal_id, _target_id) = setup!();
        client.vote(&proposal_id, &accounts.user2, &false);
        let proposal = client.get_proposal(&proposal_id);
        assert_eq!(proposal.for_votes, 0);
        assert_eq!(proposal.against_votes, FUNDS);
    }

    #[test]
    fn vote_twice_is_invalid() {
        let (_env, client, accounts, proposal_id, _target_id) = setup!();
        client.vote(&proposal_id, &accounts.user2, &true);
        let err = client
            .try_vote(&proposal_id, &accounts.user2, &true)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::InvalidInput);
    }

    #[test]
    fn initialize_is_one_time_and_vote_requires_initialization() {
        let (env, client, accounts, target_id) = unbonded!();
        let admin = Address::generate(&env);
        let sac = env.register_stellar_asset_contract_v2(admin);
        let token = sac.address();
        let token_admin = StellarAssetClient::new(&env, &token);
        client.configure_bond(&token, &BOND, &accounts.deployer);
        token_admin.mint(&accounts.user1, &FUNDS);
        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        let err = client
            .try_vote(&proposal_id, &accounts.user2, &true)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::NotInitialized);

        client.initialize(&token);
        assert_eq!(
            client
                .try_initialize(&Address::generate(&env))
                .unwrap_err()
                .unwrap(),
            ForgeError::AlreadyInitialized
        );
    }

    #[test]
    fn vote_weight_uses_unequal_token_balances() {
        let (env, token, _tc, _contract_id, client, accounts, target_id) = fresh_bond!();
        let token_admin = StellarAssetClient::new(&env, &token);
        // Existing fixture mints FUNDS to user2 and user3. Add unequal
        // balances to demonstrate that the weight is read from SEP-41.
        token_admin.mint(&accounts.user2, &17);
        token_admin.mint(&accounts.user3, &43);
        crate::vote_fixtures::lock_votes(&client, &accounts.user2);
        crate::vote_fixtures::lock_votes(&client, &accounts.user3);
        env.ledger().with_mut(|l| l.sequence_number += 1);
        let id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.vote(&id, &accounts.user2, &true);
        client.vote(&id, &accounts.user3, &false);
        let proposal = client.get_proposal(&id);
        assert_eq!(proposal.for_votes, FUNDS + 17);
        assert_eq!(proposal.against_votes, FUNDS + 43);
    }

    #[test]
    fn vote_rejects_zero_balance() {
        let (_env, _token, _tc, _contract_id, client, accounts, target_id) = fresh_bond!();
        let id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&_env),
            &DURATION,
            &soroban_sdk::Vec::new(&_env),
            &None,
        );
        let voter = Address::generate(&_env);
        assert_eq!(
            client.try_vote(&id, &voter, &true).unwrap_err().unwrap(),
            ForgeError::InvalidInput
        );
        assert!(!client.has_voted(&id, &voter));
    }

    #[test]
    fn vote_weight_overflow_is_rejected() {
        let (env, _token, _tc, _contract_id, client, accounts, target_id) = fresh_bond!();
        let id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        let mut proposal = client.get_proposal(&id);
        proposal.for_votes = i128::MAX;
        env.as_contract(&_contract_id, || {
            env.storage()
                .persistent()
                .set(&DataKey::Proposal(id), &proposal);
        });
        assert_eq!(
            client
                .try_vote(&id, &accounts.user2, &true)
                .unwrap_err()
                .unwrap(),
            ForgeError::ArithmeticOverflow
        );
    }

    #[test]
    fn vote_after_deadline_is_rejected() {
        let (env, client, accounts, proposal_id, _target_id) = setup!();
        env.ledger().set_timestamp(START + DURATION);
        let err = client
            .try_vote(&proposal_id, &accounts.user2, &true)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::DeadlineReached);
    }

    #[test]
    fn vote_missing_proposal_is_not_found() {
        let (_env, client, accounts, _id, _target_id) = setup!();
        let err = client
            .try_vote(&999, &accounts.user2, &true)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::NotFound);
    }

    // -------------------------------------------------------------------
    // Delegated-voting conservation and duplicate-vote coverage (issue #607)
    // -------------------------------------------------------------------

    /// Moving tokens after proposal creation neither creates nor duplicates
    /// voting power: both keep exactly the weight they had locked.
    #[test]
    fn delegated_voting_power_is_counted_once() {
        let (env, token, _tc, _contract_id, client, accounts, target_id) = fresh_bond!();
        let stellar = StellarAssetClient::new(&env, &token);

        // Give user1 extra tokens to delegate so the numbers are readable.
        stellar.mint(&accounts.user1, &(FUNDS * 2));
        crate::vote_fixtures::lock_votes(&client, &accounts.user1);
        env.ledger().with_mut(|l| l.sequence_number += 1);

        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );

        // Delegation: user1 -> user2 via token transfer.
        stellar.transfer(&accounts.user1, &accounts.user2, &FUNDS);

        // Weight is what each account locked before creation; the wallet
        // transfer changes neither.
        let user2_weight = FUNDS;
        let user1_weight = client.get_deposit(&accounts.user1);
        assert_eq!(user1_weight, FUNDS * 3);

        // user2 votes with its own locked weight.
        client.vote(&proposal_id, &accounts.user2, &true);

        // user1 votes with its full locked weight.
        client.vote(&proposal_id, &accounts.user1, &false);

        let proposal = client.get_proposal(&proposal_id);

        assert_eq!(
            proposal.for_votes, user2_weight,
            "for_votes must equal user2's locked weight"
        );
        assert_eq!(
            proposal.against_votes, user1_weight,
            "against_votes must equal user1's locked weight"
        );
        assert_eq!(
            proposal.for_votes + proposal.against_votes,
            user2_weight + user1_weight,
            "tally must equal the sum of cast vote weights"
        );
    }

    /// After a voter has already voted, further token transfers to that voter
    /// (repeated delegation) do not let them vote again. A fresh voter who
    /// receives tokens can still vote with that weight.
    #[test]
    fn repeated_delegation_does_not_duplicate_power() {
        let (env, token, _tc, _contract_id, client, accounts, target_id) = fresh_bond!();
        let stellar = StellarAssetClient::new(&env, &token);

        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );

        // First delegation: user1 -> user2 (half of user1's balance).
        stellar.transfer(&accounts.user1, &accounts.user2, &(FUNDS / 2));
        client.vote(&proposal_id, &accounts.user2, &true);

        // Repeated delegation: mint more to user1 and transfer again.
        stellar.mint(&accounts.user1, &FUNDS);
        stellar.transfer(&accounts.user1, &accounts.user2, &(FUNDS / 2));

        let dup_err = client
            .try_vote(&proposal_id, &accounts.user2, &true)
            .unwrap_err()
            .unwrap();
        assert_eq!(dup_err, ForgeError::InvalidInput);

        // A fresh voter (user3) can still vote with their own balance.
        let user3_balance = stellar.balance(&accounts.user3);
        client.vote(&proposal_id, &accounts.user3, &false);
        assert_eq!(
            stellar.balance(&accounts.user3),
            user3_balance,
            "voting must not spend tokens"
        );
    }

    /// The aggregate tally must equal the sum of accepted vote records.
    #[test]
    fn aggregate_tally_equals_sum_of_vote_records() {
        let (env, token, _tc, _contract_id, client, accounts, target_id) = fresh_bond!();
        let stellar = StellarAssetClient::new(&env, &token);

        // Distribute tokens unevenly across three voters.
        stellar.mint(&accounts.user2, &FUNDS);
        stellar.mint(&accounts.user3, &(FUNDS * 2));
        crate::vote_fixtures::lock_votes(&client, &accounts.user2);
        crate::vote_fixtures::lock_votes(&client, &accounts.user3);
        env.ledger().with_mut(|l| l.sequence_number += 1);

        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );

        let w1 = client.get_deposit(&accounts.user1);
        let w2 = client.get_deposit(&accounts.user2);
        let w3 = client.get_deposit(&accounts.user3);

        client.vote(&proposal_id, &accounts.user1, &true);
        client.vote(&proposal_id, &accounts.user2, &true);
        client.vote(&proposal_id, &accounts.user3, &false);

        let proposal = client.get_proposal(&proposal_id);

        assert_eq!(
            proposal.for_votes,
            w1 + w2,
            "for_votes must equal the sum of for weights"
        );
        assert_eq!(
            proposal.against_votes, w3,
            "against_votes must equal the sum of against weights"
        );
        assert_eq!(
            proposal.for_votes + proposal.against_votes,
            w1 + w2 + w3,
            "tally must equal the sum of all vote weights"
        );
    }

    /// A vote cast at the deadline boundary: one ledger tick before the
    /// deadline succeeds, exactly at the deadline is rejected with
    /// `DeadlineReached`.
    #[test]
    fn vote_at_deadline_boundary() {
        let (env, _token, _tc, _contract_id, client, accounts, target_id) = fresh_bond!();

        let proposal_id = client.propose(
            &accounts.user2,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );

        let proposal = client.get_proposal(&proposal_id);
        let deadline = proposal.voting_ends;

        // One tick before the deadline: vote succeeds.
        env.ledger().set_timestamp(deadline - 1);
        client.vote(&proposal_id, &accounts.user2, &true);

        // Exactly at the deadline: vote is rejected.
        env.ledger().set_timestamp(deadline);
        let err = client
            .try_vote(&proposal_id, &accounts.user2, &false)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::DeadlineReached);
    }

    /// Token transfers that change a voter's balance after they have voted do
    /// not retroactively change the already-recorded vote weight: the weight is
    /// captured at vote time and stored in the proposal.
    #[test]
    fn delegation_changes_after_vote_do_not_affect_cast_vote() {
        let (env, token, _tc, _contract_id, client, accounts, target_id) = fresh_bond!();
        let stellar = StellarAssetClient::new(&env, &token);

        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );

        // Delegate before voting (half of user1's balance).
        stellar.transfer(&accounts.user1, &accounts.user2, &(FUNDS / 2));
        // The transfer happened after creation, so only the snapshot counts.
        let weight_before = FUNDS;

        client.vote(&proposal_id, &accounts.user2, &true);

        // Reverse the delegation after the vote.
        stellar.transfer(&accounts.user2, &accounts.user1, &(FUNDS / 2));
        // user2 retains their original FUNDS from fresh_bond!() plus the
        // reversal returns the delegated half, so user2 is back to their
        // starting balance.
        assert_eq!(
            stellar.balance(&accounts.user2),
            FUNDS,
            "user2 should be back to their starting balance after reversal"
        );

        // The recorded vote weight must still reflect the weight at vote time.
        let proposal = client.get_proposal(&proposal_id);
        assert_eq!(
            proposal.for_votes, weight_before,
            "vote weight must be captured at vote time"
        );

        // user2 must not be able to vote again.
        let err = client
            .try_vote(&proposal_id, &accounts.user2, &false)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::InvalidInput);
    }

    /// A failed vote attempt must leave the proposal's tally and state
    /// unchanged.
    #[test]
    fn failed_vote_does_not_change_proposal_state() {
        let (env, _token, _tc, _contract_id, client, accounts, target_id) = fresh_bond!();

        // user2 unlocks everything before creation, so the vote is rejected.
        client.withdraw_votes(&accounts.user2, &FUNDS);
        env.ledger().with_mut(|l| l.sequence_number += 1);

        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );

        let before = client.get_proposal(&proposal_id);

        let err = client
            .try_vote(&proposal_id, &accounts.user2, &true)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::InvalidInput);

        let after = client.get_proposal(&proposal_id);
        assert_eq!(after.for_votes, before.for_votes);
        assert_eq!(after.against_votes, before.against_votes);
        assert_eq!(after.state, before.state);
    }

    #[test]
    fn execute_before_deadline_is_invalid() {
        let (_env, client, _accounts, proposal_id, _target_id) = setup!();
        let err = client.try_execute(&proposal_id).unwrap_err().unwrap();
        assert_eq!(err, ForgeError::InvalidInput);
    }

    #[test]
    fn execute_after_deadline_passes_majority() {
        let (env, client, accounts, proposal_id, _target_id) = setup!();
        client.vote(&proposal_id, &accounts.user2, &true);
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&proposal_id);
        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Succeeded
        );
    }

    #[test]
    fn execute_after_deadline_defeats_minority() {
        let (env, client, accounts, proposal_id, _target_id) = setup!();
        client.vote(&proposal_id, &accounts.user2, &false);
        client.vote(&proposal_id, &accounts.user3, &true);
        client.vote(&proposal_id, &accounts.validator, &false);
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&proposal_id);
        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Defeated
        );
    }

    #[test]
    fn execute_tie_is_defeated() {
        let (env, client, accounts, proposal_id, _target_id) = setup!();
        client.vote(&proposal_id, &accounts.user2, &true);
        client.vote(&proposal_id, &accounts.user3, &false);
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&proposal_id);
        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Defeated
        );
    }

    #[test]
    fn execute_no_votes_is_defeated() {
        let (env, client, _accounts, proposal_id, _target_id) = setup!();
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&proposal_id);
        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Defeated
        );
    }

    #[test]
    fn execute_twice_is_invalid() {
        let (env, client, accounts, proposal_id, _target_id) = setup!();
        client.vote(&proposal_id, &accounts.user2, &true);
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&proposal_id); // Active -> Succeeded
        client.execute(&proposal_id); // Succeeded -> Executed
        let err = client.try_execute(&proposal_id).unwrap_err().unwrap(); // Executed -> rejected
        assert_eq!(err, ForgeError::InvalidInput);
    }

    #[test]
    fn execute_missing_proposal_is_not_found() {
        let (_env, client, _accounts, _id, _target_id) = setup!();
        let err = client.try_execute(&999).unwrap_err().unwrap();
        assert_eq!(err, ForgeError::NotFound);
    }

    #[test]
    fn get_proposal_missing_is_not_found() {
        let (_env, client, _accounts, _id, _target_id) = setup!();
        let err = client.try_get_proposal(&999).unwrap_err().unwrap();
        assert_eq!(err, ForgeError::NotFound);
    }

    #[test]
    fn proposal_status_missing_is_not_found() {
        let (_env, client, _accounts, _id, _target_id) = setup!();
        let err = client.try_get_proposal_status(&999).unwrap_err().unwrap();
        assert_eq!(err, ForgeError::NotFound);
    }

    #[test]
    fn proposal_status_tracks_active_readiness() {
        let (_env, client, accounts, proposal_id, _target_id) = setup!();
        let status = client.get_proposal_status(&proposal_id);
        assert_eq!(status.proposal_id, proposal_id);
        assert_eq!(status.state, ProposalState::Active);
        assert_eq!(status.for_votes, 0);
        assert_eq!(status.against_votes, 0);
        assert_eq!(status.voting_ends, START + DURATION);
        assert!(!status.is_executable);
        assert!(!status.is_retryable);

        client.vote(&proposal_id, &accounts.user2, &true);
        let status = client.get_proposal_status(&proposal_id);
        assert_eq!(status.for_votes, FUNDS);
        assert_eq!(status.against_votes, 0);
        assert_eq!(status.voting_ends, START + DURATION);
        assert!(!status.is_executable);
        assert!(!status.is_retryable);
    }

    #[test]
    fn proposal_status_marks_succeeded_executable_then_terminal() {
        let (env, client, accounts, proposal_id, _target_id) = setup!();
        client.vote(&proposal_id, &accounts.user2, &true);
        env.ledger().set_timestamp(START + DURATION + 1);

        client.execute(&proposal_id);
        let status = client.get_proposal_status(&proposal_id);
        assert_eq!(status.state, ProposalState::Succeeded);
        assert_eq!(status.for_votes, FUNDS);
        assert_eq!(status.voting_ends, 0);
        assert!(status.is_executable);
        assert!(status.is_retryable);

        client.execute(&proposal_id);
        let status = client.get_proposal_status(&proposal_id);
        assert_eq!(status.state, ProposalState::Executed);
        assert_eq!(status.voting_ends, 0);
        assert!(!status.is_executable);
        assert!(!status.is_retryable);
    }

    #[test]
    fn proposal_status_keeps_failed_dispatch_retryable() {
        let (env, _token, _token_client, _contract_id, client, accounts) = bonded_env!();
        let target_id = env.register(MockTarget, ());
        let target = MockTargetClient::new(&env, &target_id);
        target.set_revert(&true);
        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.vote(&proposal_id, &accounts.user2, &true);
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&proposal_id);

        let status = client.get_proposal_status(&proposal_id);
        assert_eq!(status.state, ProposalState::Succeeded);
        assert!(status.is_executable);
        assert!(status.is_retryable);

        let err = client.try_execute(&proposal_id).unwrap_err().unwrap();
        assert_eq!(err, ForgeError::ContractInvocationFailed);
        let status = client.get_proposal_status(&proposal_id);
        assert_eq!(status.state, ProposalState::Succeeded);
        assert!(status.is_executable);
        assert!(status.is_retryable);

        target.set_revert(&false);
        client.execute(&proposal_id);
        let status = client.get_proposal_status(&proposal_id);
        assert_eq!(status.state, ProposalState::Executed);
        assert!(!status.is_executable);
        assert!(!status.is_retryable);
    }

    #[test]
    fn proposal_status_waits_for_pending_dependency() {
        let (env, client, accounts, parent_id, target_id) = setup!();
        let child_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::vec![&env, parent_id],
            &None,
        );
        client.vote(&child_id, &accounts.user2, &true);
        client.vote(&parent_id, &accounts.user2, &true);
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&child_id);

        let status = client.get_proposal_status(&child_id);
        assert_eq!(status.state, ProposalState::Succeeded);
        assert!(!status.is_executable);
        assert!(status.is_retryable);

        client.execute(&parent_id);
        let status = client.get_proposal_status(&child_id);
        assert!(!status.is_executable);
        assert!(status.is_retryable);

        client.execute(&parent_id);
        let status = client.get_proposal_status(&child_id);
        assert_eq!(status.state, ProposalState::Succeeded);
        assert!(status.is_executable);
        assert!(status.is_retryable);
    }

    #[test]
    fn proposal_status_blocks_retry_when_dependency_is_defeated() {
        let (env, client, accounts, parent_id, target_id) = setup!();
        let child_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::vec![&env, parent_id],
            &None,
        );
        client.vote(&child_id, &accounts.user2, &true);
        client.vote(&parent_id, &accounts.user2, &false);
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&child_id);
        client.execute(&parent_id);

        let status = client.get_proposal_status(&child_id);
        assert_eq!(status.state, ProposalState::Succeeded);
        assert!(!status.is_executable);
        assert!(!status.is_retryable);
    }

    #[test]
    fn proposal_status_reports_defeated_and_cancelled_as_terminal() {
        let (env, client, accounts, defeated_id, target_id) = setup!();
        let cancelled_id = client.propose(
            &accounts.user3,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.cancel_proposal(&cancelled_id, &accounts.user3);
        client.vote(&defeated_id, &accounts.user2, &false);
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&defeated_id);

        let status = client.get_proposal_status(&defeated_id);
        assert_eq!(status.state, ProposalState::Defeated);
        assert_eq!(status.for_votes, 0);
        assert_eq!(status.against_votes, FUNDS);
        assert_eq!(status.voting_ends, 0);
        assert!(!status.is_executable);
        assert!(!status.is_retryable);

        let status = client.get_proposal_status(&cancelled_id);
        assert_eq!(status.state, ProposalState::Cancelled);
        assert_eq!(status.voting_ends, 0);
        assert!(!status.is_executable);
        assert!(!status.is_retryable);
    }

    #[test]
    fn proposal_status_query_does_not_mutate_state_or_emit_events() {
        let (env, _token, _token_client, contract_id, client, accounts, target_id) = fresh_bond!();
        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.vote(&proposal_id, &accounts.user2, &true);

        let proposal_before = client.get_proposal(&proposal_id);
        let ttl_before = env.as_contract(&contract_id, || {
            env.storage()
                .persistent()
                .get_ttl(&DataKey::Proposal(proposal_id))
        });
        let events_before = env.events().all().events().len();
        let sequence_before = env.ledger().sequence();

        let _ = client.get_proposal_status(&proposal_id);

        assert_eq!(client.get_proposal(&proposal_id), proposal_before);
        assert_eq!(
            env.as_contract(&contract_id, || {
                env.storage()
                    .persistent()
                    .get_ttl(&DataKey::Proposal(proposal_id))
            }),
            ttl_before,
            "status query changed TTL"
        );
        assert_eq!(env.events().all().events().len(), events_before);
        assert_eq!(env.ledger().sequence(), sequence_before);
    }

    #[test]
    fn cancel_active_proposal_succeeds() {
        let (_env, client, accounts, proposal_id, _target_id) = setup!();
        client.cancel_proposal(&proposal_id, &accounts.user1);
        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Cancelled
        );
    }

    #[test]
    fn cancel_immediately_after_propose_succeeds() {
        let (env, client, accounts, _id, target_id) = setup!();
        let fresh_id = client.propose(
            &accounts.user3,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.cancel_proposal(&fresh_id, &accounts.user3);
        assert_eq!(
            client.get_proposal(&fresh_id).state,
            ProposalState::Cancelled
        );
    }

    #[test]
    fn cancel_after_voting_starts_or_quorum_is_rejected() {
        let (env, client, accounts, proposal_id, _target_id) = setup!();
        client.vote(&proposal_id, &accounts.user2, &true);
        client.vote(&proposal_id, &accounts.user3, &true);
        env.ledger().set_timestamp(START + DURATION + 1);
        let err = client
            .try_cancel_proposal(&proposal_id, &accounts.user1)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::InvalidInput);
    }

    #[test]
    fn governance_policy_configuration_bounds_and_auth() {
        let (_env, _token, _token_client, _contract_id, client, _accounts, _target_id) =
            fresh_bond!();
        // Bounds validation
        assert_eq!(
            client
                .try_set_governance_policy(&10_001, &0, &DURATION)
                .unwrap_err()
                .unwrap(),
            ForgeError::InvalidInput
        );
        assert_eq!(
            client
                .try_set_governance_policy(&5_000, &-1, &DURATION)
                .unwrap_err()
                .unwrap(),
            ForgeError::InvalidInput
        );
        assert_eq!(
            client
                .try_set_governance_policy(&5_000, &0, &0)
                .unwrap_err()
                .unwrap(),
            ForgeError::InvalidInput
        );

        // Valid update with mock_all_auths
        client.set_governance_policy(&6_000, &1_000, &10_000);
        let policy = client.get_governance_policy();
        assert_eq!(policy.quorum_bps, 6_000);
        assert_eq!(policy.min_participation, 1_000);
        assert_eq!(policy.voting_period, 10_000);
    }

    #[test]
    fn governance_address_change_requires_acceptance_and_can_be_cancelled() {
        let (env, _token, _token_client, contract_id, client, accounts) = bonded_env!();
        let current = contract_id.clone();

        client.set_governance_address(&accounts.user2);
        let emitted = env.events().all().filter_by_contract(&contract_id);
        assert_eq!(
            emitted.events(),
            std::vec![events::GovernanceChangeProposed {
                current: current.clone(),
                proposed: accounts.user2.clone(),
            }
            .to_xdr(&env, &contract_id),]
            .as_slice()
        );
        assert_eq!(
            client.get_pending_governance_address(),
            Some(accounts.user2.clone())
        );
        assert_eq!(
            env.as_contract(&contract_id, || env
                .storage()
                .instance()
                .get::<_, Address>(&DataKey::Governance)),
            None
        );
        assert_eq!(
            client
                .try_accept_governance_address(&accounts.user3)
                .unwrap_err()
                .unwrap(),
            ForgeError::Unauthorized
        );

        client.cancel_governance_address_change();
        let emitted = env.events().all().filter_by_contract(&contract_id);
        assert_eq!(
            emitted.events(),
            std::vec![events::GovernanceChangeCancelled {
                current: current.clone(),
                cancelled: accounts.user2.clone(),
            }
            .to_xdr(&env, &contract_id),]
            .as_slice()
        );
        assert_eq!(client.get_pending_governance_address(), None);

        client.set_governance_address(&accounts.user3);
        let emitted = env.events().all().filter_by_contract(&contract_id);
        assert_eq!(
            emitted.events(),
            std::vec![events::GovernanceChangeProposed {
                current: current.clone(),
                proposed: accounts.user3.clone(),
            }
            .to_xdr(&env, &contract_id),]
            .as_slice()
        );
        assert_eq!(
            client.get_pending_governance_address(),
            Some(accounts.user3.clone())
        );
        client.accept_governance_address(&accounts.user3);
        let emitted = env.events().all().filter_by_contract(&contract_id);
        assert_eq!(
            emitted.events(),
            std::vec![events::GovernanceChangeAccepted {
                previous: current,
                current: accounts.user3.clone(),
            }
            .to_xdr(&env, &contract_id),]
            .as_slice()
        );
        assert_eq!(client.get_pending_governance_address(), None);
        assert_eq!(
            env.as_contract(&contract_id, || env
                .storage()
                .instance()
                .get::<_, Address>(&DataKey::Governance)),
            Some(accounts.user3.clone())
        );
    }

    #[test]
    fn governance_policy_guide_examples_pass_and_fail_at_documented_values() {
        let (env, _token, _token_client, _contract_id, client, accounts, target_id) = fresh_bond!();

        // Small team: 20,000 for / 10,000 against passes; 10,000 / 15,000 fails.
        client.set_governance_policy(&6_000, &1_000, &10_000);
        let small_pass = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &0,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        assert_eq!(client.get_proposal(&small_pass).voting_ends, START + 10_000);
        client.vote(&small_pass, &accounts.user2, &true);
        client.vote(&small_pass, &accounts.user3, &true);
        client.vote(&small_pass, &accounts.validator, &false);
        env.ledger().set_timestamp(START + 10_000);
        client.execute(&small_pass);
        assert_eq!(
            client.get_proposal(&small_pass).state,
            ProposalState::Succeeded
        );

        // Token community: 66.67% approval fails a 75% quorum.
        client.set_governance_policy(&7_500, &2_000, &10_000);
        let community_fail = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &0,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.vote(&community_fail, &accounts.user2, &true);
        client.vote(&community_fail, &accounts.user3, &true);
        client.vote(&community_fail, &accounts.validator, &false);
        env.ledger().set_timestamp(START + 20_000);
        client.execute(&community_fail);
        assert_eq!(
            client.get_proposal(&community_fail).state,
            ProposalState::Defeated
        );

        // Cautious treasury: 20,000 for passes; 10,000 / 10,000 fails 60% quorum.
        client.set_governance_policy(&6_000, &15_000, &5_000);
        let treasury_pass = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &0,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        assert_eq!(
            client.get_proposal(&treasury_pass).voting_ends,
            START + 25_000
        );
        client.vote(&treasury_pass, &accounts.user2, &true);
        client.vote(&treasury_pass, &accounts.user3, &true);
        env.ledger().set_timestamp(START + 25_000);
        client.execute(&treasury_pass);
        assert_eq!(
            client.get_proposal(&treasury_pass).state,
            ProposalState::Succeeded
        );

        let treasury_fail = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &0,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.vote(&treasury_fail, &accounts.user2, &true);
        client.vote(&treasury_fail, &accounts.user3, &false);
        env.ledger().set_timestamp(START + 30_000);
        client.execute(&treasury_fail);
        assert_eq!(
            client.get_proposal(&treasury_fail).state,
            ProposalState::Defeated
        );
    }

    #[test]
    fn proposal_finalization_applies_snapshot_policy_without_changing_existing() {
        let (env, _token, _token_client, _contract_id, client, accounts, target_id) = fresh_bond!();
        // Proposal 1 created under default/unconstrained policy (50% simple majority)
        let p1 = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );

        // Governance updates policy to require 75% approval (7_500 bps) and 2_000 min participation
        client.set_governance_policy(&7_500, &2_000, &DURATION);

        // Proposal 2 created under the new strict policy
        let p2 = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );

        // Vote: user2 (10,000) votes for, user3 (10,000) votes against, validator (10,000) votes for.
        // Total: 20,000 for, 10,000 against = 66.6% approval.
        client.vote(&p1, &accounts.user2, &true);
        client.vote(&p1, &accounts.user3, &false);
        client.vote(&p1, &accounts.validator, &true);

        client.vote(&p2, &accounts.user2, &true);
        client.vote(&p2, &accounts.user3, &false);
        client.vote(&p2, &accounts.validator, &true);

        env.ledger().set_timestamp(START + DURATION + 1);

        // P1 finalizes under its snapshotted policy: 66.6% > 50% majority -> Succeeded!
        client.execute(&p1);
        assert_eq!(client.get_proposal(&p1).state, ProposalState::Succeeded);

        // P2 finalizes under its snapshotted strict policy: 66.6% < 75% -> Defeated!
        client.execute(&p2);
        assert_eq!(client.get_proposal(&p2).state, ProposalState::Defeated);
    }

    #[test]
    fn governance_policy_quorum_pass_fail_and_exact_period_boundaries() {
        let (env, _token, _token_client, _contract_id, client, accounts, target_id) = fresh_bond!();
        // Require 6_000 bps (60%) and 15_000 min participation, duration 5_000
        client.set_governance_policy(&6_000, &15_000, &5_000);

        let p1 = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &0, // Use policy duration (5_000)
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        let proposal = client.get_proposal(&p1);
        assert_eq!(proposal.voting_ends, START + 5_000);

        // Exact boundary checks:
        // At START + 4_999: voting is OPEN
        env.ledger().set_timestamp(START + 4_999);
        client.vote(&p1, &accounts.user2, &true); // 10,000
        client.vote(&p1, &accounts.user3, &true); // 10,000 -> total 20,000 for (100%)
                                                  // Cannot execute before deadline
        assert_eq!(
            client.try_execute(&p1).unwrap_err().unwrap(),
            ForgeError::InvalidInput
        );

        // At START + 5_000: voting has CLOSED
        env.ledger().set_timestamp(START + 5_000);
        assert_eq!(
            client
                .try_vote(&p1, &accounts.validator, &false)
                .unwrap_err()
                .unwrap(),
            ForgeError::DeadlineReached
        );
        // Can execute now
        client.execute(&p1);
        assert_eq!(client.get_proposal(&p1).state, ProposalState::Succeeded);
    }

    #[test]
    fn cancel_proposal_start_boundary_and_bond_conservation() {
        let (env, _token, token_client, _contract_id, client, accounts, target_id) = fresh_bond!();
        let initial_proposer_bal = token_client.balance(&accounts.user1);
        let initial_contract_bal =
            crate::vote_fixtures::bond_custody(&token_client, &client.address);

        // Create proposal with delay = 1_000, duration = 5_000
        let delay = 1_000;
        let p = client.propose_with_delay(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &delay,
            &5_000,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        assert_eq!(client.get_voting_start(&p), START + delay);
        assert_eq!(
            token_client.balance(&accounts.user1),
            initial_proposer_bal - BOND
        );
        assert_eq!(
            crate::vote_fixtures::bond_custody(&token_client, &client.address),
            initial_contract_bal + BOND
        );

        // Voting at START + 999 fails (voting has not started yet)
        env.ledger().set_timestamp(START + 999);
        assert_eq!(
            client
                .try_vote(&p, &accounts.user2, &true)
                .unwrap_err()
                .unwrap(),
            ForgeError::InvalidInput
        );

        // Proposer cancels before voting start (at START + 999)
        client.cancel_proposal(&p, &accounts.user1);
        assert_eq!(client.get_proposal(&p).state, ProposalState::Cancelled);
        assert_eq!(client.get_proposal(&p).bond_state, BondState::Refunded);

        // Bond is refunded exactly once and conserved
        assert_eq!(token_client.balance(&accounts.user1), initial_proposer_bal);
        assert_eq!(
            crate::vote_fixtures::bond_custody(&token_client, &client.address),
            initial_contract_bal
        );

        // Cancelled proposal rejects votes and execution
        assert_eq!(
            client
                .try_vote(&p, &accounts.user2, &true)
                .unwrap_err()
                .unwrap(),
            ForgeError::InvalidInput
        );
        assert_eq!(
            client.try_execute(&p).unwrap_err().unwrap(),
            ForgeError::InvalidInput
        );

        // Exact start boundary: create another proposal with delay
        let p2 = client.propose_with_delay(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &delay,
            &5_000,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        let p2_start = client.get_voting_start(&p2);
        // Advance to exact start boundary
        env.ledger().set_timestamp(p2_start);

        // Cancellation at or after voting start is rejected
        assert_eq!(
            client
                .try_cancel_proposal(&p2, &accounts.user1)
                .unwrap_err()
                .unwrap(),
            ForgeError::InvalidInput
        );

        // Voting at exact start boundary succeeds
        client.vote(&p2, &accounts.user2, &true);
        assert_eq!(client.get_proposal(&p2).for_votes, FUNDS);
    }

    #[test]
    fn cancel_by_non_proposer_is_unauthorized() {
        let (_env, client, accounts, proposal_id, _target_id) = setup!();
        let err = client
            .try_cancel_proposal(&proposal_id, &accounts.user2)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::Unauthorized);
    }

    #[test]
    fn cancel_missing_proposal_is_not_found() {
        let (_env, client, accounts, _id, _target_id) = setup!();
        let err = client
            .try_cancel_proposal(&999, &accounts.user1)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::NotFound);
    }

    #[test]
    fn double_cancel_is_invalid() {
        let (_env, client, accounts, proposal_id, _target_id) = setup!();
        client.cancel_proposal(&proposal_id, &accounts.user1);
        let err = client
            .try_cancel_proposal(&proposal_id, &accounts.user1)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::InvalidInput);
    }

    #[test]
    fn cancel_then_vote_is_invalid() {
        let (_env, client, accounts, proposal_id, _target_id) = setup!();
        client.cancel_proposal(&proposal_id, &accounts.user1);
        let err = client
            .try_vote(&proposal_id, &accounts.user2, &true)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::InvalidInput);
    }

    #[test]
    fn cancel_then_execute_is_invalid() {
        let (_env, client, accounts, proposal_id, _target_id) = setup!();
        client.cancel_proposal(&proposal_id, &accounts.user1);
        let err = client.try_execute(&proposal_id).unwrap_err().unwrap();
        assert_eq!(err, ForgeError::InvalidInput);
    }

    #[test]
    fn cancel_after_execute_is_invalid() {
        let (env, client, accounts, proposal_id, _target_id) = setup!();
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&proposal_id);
        let err = client
            .try_cancel_proposal(&proposal_id, &accounts.user1)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::InvalidInput);
    }

    // -------------------------------------------------------------------
    // Cross-Contract Invocation & State Verification (Issue 58)
    // -------------------------------------------------------------------

    #[test]
    fn execute_dispatches_to_mock_target_and_changes_state_once() {
        let (env, client, accounts, proposal_id, target_id) = setup!();
        let mock_target = MockTargetClient::new(&env, &target_id);
        assert_eq!(mock_target.count(), 0);
        assert_eq!(mock_target.last_payload(), None);

        // Pass proposal with strict majority:
        client.vote(&proposal_id, &accounts.user2, &true);
        env.ledger().set_timestamp(START + DURATION + 1);

        // First execute: finalises Active -> Succeeded (target invocation not yet run)
        client.execute(&proposal_id);
        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Succeeded
        );
        assert_eq!(mock_target.count(), 0);

        // Second execute: performs cross-contract call, transitions Succeeded -> Executed
        client.execute(&proposal_id);
        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Executed
        );
        assert_eq!(mock_target.count(), 1);
        assert_eq!(mock_target.last_payload(), Some(payload(&env)));

        // Third execute on Executed proposal: rejected, target state remains 1
        let err = client.try_execute(&proposal_id).unwrap_err().unwrap();
        assert_eq!(err, ForgeError::InvalidInput);
        assert_eq!(mock_target.count(), 1);
    }

    #[test]
    fn execute_result_decoding_failure_preserves_proposal_bond_and_events() {
        let (env, _token, tc, contract_id, client, accounts) = bonded_env!();
        let target_id = env.register(MockTarget, ());
        let target = MockTargetClient::new(&env, &target_id);
        target.set_failure_schedule(&FailureSchedule::MalformedResult);
        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.vote(&proposal_id, &accounts.user2, &true);
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&proposal_id);
        let bond_before = crate::vote_fixtures::bond_custody(&tc, &contract_id);

        let err = client.try_execute(&proposal_id).unwrap_err().unwrap();
        assert_eq!(err, ForgeError::ContractInvocationFailed);
        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Succeeded
        );
        assert_eq!(
            client.get_proposal(&proposal_id).bond_state,
            BondState::Posted
        );
        assert_eq!(target.count(), 0);
        assert!(target.trace().is_empty());
        assert_eq!(
            crate::vote_fixtures::bond_custody(&tc, &contract_id),
            bond_before
        );
        assert_eq!(bond_held(&env, &contract_id), BOND);
        assert!(dao_events(&env, &contract_id).is_empty());

        target.set_failure_schedule(&FailureSchedule::None);
        client.execute(&proposal_id);
        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Executed
        );
        assert_eq!(target.count(), 1);
        assert_eq!(tc.balance(&accounts.user1), FUNDS);
        assert_eq!(crate::vote_fixtures::bond_custody(&tc, &contract_id), 0);
        assert_eq!(bond_held(&env, &contract_id), 0);
    }

    #[test]
    fn execute_dispatch_failure_is_retryable_and_preserves_bond_until_success() {
        let (env, _token, tc, contract_id, client, accounts) = bonded_env!();
        let target_id = env.register(MockTarget, ());
        let mock_target = MockTargetClient::new(&env, &target_id);
        mock_target.set_revert(&true);

        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );

        client.vote(&proposal_id, &accounts.user2, &true);
        env.ledger().set_timestamp(START + DURATION + 1);

        // Finalise Active -> Succeeded
        client.execute(&proposal_id);
        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Succeeded
        );
        assert_eq!(
            client.get_proposal(&proposal_id).bond_state,
            BondState::Posted
        );
        assert_eq!(crate::vote_fixtures::bond_custody(&tc, &contract_id), BOND);
        assert_eq!(tc.balance(&accounts.user1), FUNDS - BOND);
        assert_eq!(bond_held(&env, &contract_id), BOND);

        // Multiple failed dispatches do not terminalize the proposal or release
        // its bond, and the target records no reverted invocation.
        for _ in 0..2 {
            let err = client.try_execute(&proposal_id).unwrap_err().unwrap();
            assert_eq!(err, ForgeError::ContractInvocationFailed);
            assert_eq!(
                client.get_proposal(&proposal_id).state,
                ProposalState::Succeeded
            );
            assert_eq!(mock_target.count(), 0);
            assert_eq!(crate::vote_fixtures::bond_custody(&tc, &contract_id), BOND);
            assert_eq!(bond_held(&env, &contract_id), BOND);
        }

        // A later successful dispatch completes the proposal exactly once and
        // refunds the bond. Terminal proposals reject further attempts.
        mock_target.set_revert(&false);
        client.execute(&proposal_id);
        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Executed
        );
        assert_eq!(
            client.get_proposal(&proposal_id).bond_state,
            BondState::Refunded
        );
        assert_eq!(mock_target.count(), 1);
        assert_eq!(tc.balance(&accounts.user1), FUNDS);
        assert_eq!(crate::vote_fixtures::bond_custody(&tc, &contract_id), 0);
        assert_eq!(bond_held(&env, &contract_id), 0);
        assert_eq!(
            client.try_execute(&proposal_id).unwrap_err().unwrap(),
            ForgeError::InvalidInput
        );
        assert_eq!(mock_target.count(), 1);
        assert_eq!(tc.balance(&accounts.user1), FUNDS);
        assert_eq!(crate::vote_fixtures::bond_custody(&tc, &contract_id), 0);
    }

    #[test]
    fn defeated_and_still_active_proposals_cannot_be_executed() {
        let (env, client, accounts, proposal_id, target_id) = setup!();
        let mock_target = MockTargetClient::new(&env, &target_id);

        // 1. Still-Active proposal before deadline cannot be executed
        let err_active = client.try_execute(&proposal_id).unwrap_err().unwrap();
        assert_eq!(err_active, ForgeError::InvalidInput);
        assert_eq!(mock_target.count(), 0);

        // 2. Defeated proposal cannot be executed
        client.vote(&proposal_id, &accounts.user2, &false);
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&proposal_id); // Transitions Active -> Defeated
        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Defeated
        );

        let err_defeated = client.try_execute(&proposal_id).unwrap_err().unwrap();
        assert_eq!(err_defeated, ForgeError::InvalidInput);
        assert_eq!(mock_target.count(), 0);
    }

    #[test]
    fn target_auth_requirement_is_not_satisfied_implicitly() {
        let (env, _token, _tc, _contract_id, client, accounts) = bonded_env!();
        let auth_target_id = env.register(AuthCheckingTarget, ());

        let proposal_id = client.propose(
            &accounts.user1,
            &auth_target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.vote(&proposal_id, &accounts.user2, &true);
        env.ledger().set_timestamp(START + DURATION + 1);

        client.execute(&proposal_id); // Succeeded
        let err = client.try_execute(&proposal_id).unwrap_err().unwrap();
        assert_eq!(err, ForgeError::ContractInvocationFailed);
        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Succeeded
        );
    }

    #[test]
    fn execute_is_permissionless_callable_by_unrelated_account() {
        let (env, client, accounts, proposal_id, target_id) = setup!();
        let mock_target = MockTargetClient::new(&env, &target_id);

        client.vote(&proposal_id, &accounts.user2, &true);
        env.ledger().set_timestamp(START + DURATION + 1);

        // An account that did not propose or vote triggers finalisation and execution
        client.execute(&proposal_id); // user3 or any caller
        client.execute(&proposal_id);
        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Executed
        );
        assert_eq!(mock_target.count(), 1);
    }

    #[test]
    fn events_emitted_during_proposal_lifecycle() {
        use soroban_sdk::xdr::{self, ScVal};

        let (env, token, _tc, contract_id, client, accounts) = bonded_env!();
        let target_id = env.register(MockTarget, ());

        // 1. propose emits the SAC transfer, then Proposed then BondPosted —
        //    creation and the bond join are one transaction, both keyed by
        //    proposal_id, and the pull is observable as the token's event
        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        assert_eq!(env.events().all().events().len(), 4); // transfer + 3
        assert_transfer_event(&env, &accounts.user1, &contract_id, BOND);
        let events = dao_events(&env, &contract_id);
        assert_eq!(events.len(), 3);
        let event = &events[0];
        let xdr::ContractEventBody::V0(body) = &event.body;
        assert_eq!(
            body.topics.first().unwrap(),
            &ScVal::Symbol("proposed".try_into().unwrap())
        );
        assert_eq!(body.topics.get(1).unwrap(), &ScVal::U64(proposal_id));
        let event = &events[1];
        let xdr::ContractEventBody::V0(body) = &event.body;
        assert_eq!(
            body.topics.first().unwrap(),
            &ScVal::Symbol("bond_posted".try_into().unwrap())
        );
        assert_eq!(body.topics.get(1).unwrap(), &ScVal::U64(proposal_id));
        assert_eq!(
            env.events().all().filter_by_contract(&token).events().len(),
            1,
            "the third event belongs to the token contract"
        );

        // 2. vote emits VoteCast with topic proposal_id
        client.vote(&proposal_id, &accounts.user2, &true);
        let all = env.events().all();
        let events = all.events();
        assert_eq!(events.len(), 1);
        let event = &events[0];
        let xdr::ContractEventBody::V0(body) = &event.body;
        assert_eq!(
            body.topics.first().unwrap(),
            &ScVal::Symbol("vote_cast".try_into().unwrap())
        );
        assert_eq!(body.topics.get(1).unwrap(), &ScVal::U64(proposal_id));
        let ScVal::Map(Some(map)) = &body.data else {
            panic!("VoteCast data must be a map");
        };
        let weight = map
            .iter()
            .find(|entry| entry.key == ScVal::Symbol("weight".try_into().unwrap()))
            .map(|entry| entry.val.clone())
            .unwrap();
        assert_eq!(
            weight,
            ScVal::I128(xdr::Int128Parts {
                hi: 0,
                lo: FUNDS as u64
            })
        );

        // 3. Negative assertion: failed duplicate vote emits no events
        let err = client
            .try_vote(&proposal_id, &accounts.user2, &true)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::InvalidInput);
        assert_eq!(env.events().all().events().len(), 0);

        // 4. Negative assertion: read-only get_proposal emits no events
        let _ = client.get_proposal(&proposal_id);
        assert_eq!(env.events().all().events().len(), 0);

        // 5. execute finalisation (Active -> Succeeded) emits Finalised
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&proposal_id);
        let all = env.events().all();
        let events = all.events();
        assert_eq!(events.len(), 1);
        let event = &events[0];
        let xdr::ContractEventBody::V0(body) = &event.body;
        assert_eq!(
            body.topics.first().unwrap(),
            &ScVal::Symbol("finalised".try_into().unwrap())
        );
        assert_eq!(body.topics.get(1).unwrap(), &ScVal::U64(proposal_id));

        // 6. execute invocation (Succeeded -> Executed) emits the refund
        //    transfer, Finalised and the bond release that pays the
        //    proposer back
        client.execute(&proposal_id);
        assert_eq!(env.events().all().events().len(), 3); // transfer + 2
        assert_transfer_event(&env, &contract_id, &accounts.user1, BOND);
        let events = dao_events(&env, &contract_id);
        assert_eq!(events.len(), 2);
        let event = &events[0];
        let xdr::ContractEventBody::V0(body) = &event.body;
        assert_eq!(
            body.topics.first().unwrap(),
            &ScVal::Symbol("finalised".try_into().unwrap())
        );
        assert_eq!(body.topics.get(1).unwrap(), &ScVal::U64(proposal_id));
        let event = &events[1];
        let xdr::ContractEventBody::V0(body) = &event.body;
        assert_eq!(
            body.topics.first().unwrap(),
            &ScVal::Symbol("bond_released".try_into().unwrap())
        );
        assert_eq!(body.topics.get(1).unwrap(), &ScVal::U64(proposal_id));
        assert_bond_released(
            &env,
            &contract_id,
            proposal_id,
            &token,
            BOND,
            &accounts.user1,
            false,
        );
    }

    #[test]
    fn events_emitted_on_defeated_proposal() {
        use soroban_sdk::xdr::{self, ScVal};

        let (env, token, _tc, contract_id, client, accounts) = bonded_env!();
        let target_id = env.register(MockTarget, ());

        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.vote(&proposal_id, &accounts.user2, &false);

        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&proposal_id);
        // Finalisation plus the forfeit: the bond leaves for the treasury
        // in the same invocation, so the SAC transfer event leads.
        assert_eq!(env.events().all().events().len(), 3); // transfer + 2
        assert_transfer_event(&env, &contract_id, &accounts.deployer, BOND);
        let events = dao_events(&env, &contract_id);
        assert_eq!(events.len(), 2);
        let event = &events[0];
        let xdr::ContractEventBody::V0(body) = &event.body;
        assert_eq!(
            body.topics.first().unwrap(),
            &ScVal::Symbol("finalised".try_into().unwrap())
        );
        assert_eq!(body.topics.get(1).unwrap(), &ScVal::U64(proposal_id));
        let event = &events[1];
        let xdr::ContractEventBody::V0(body) = &event.body;
        assert_eq!(
            body.topics.first().unwrap(),
            &ScVal::Symbol("bond_released".try_into().unwrap())
        );
        assert_eq!(body.topics.get(1).unwrap(), &ScVal::U64(proposal_id));
        assert_bond_released(
            &env,
            &contract_id,
            proposal_id,
            &token,
            BOND,
            &accounts.deployer,
            true,
        );
    }

    #[test]
    fn test_introspection_count_pagination_and_has_voted() {
        let (env, _token, _tc, _contract_id, client, accounts) = bonded_env!();
        let target_id = env.register(MockTarget, ());

        // 1. Initial uninitialized state
        assert_eq!(client.get_proposal_count(), 0);
        assert_eq!(client.get_proposals(&0, &10).len(), 0);

        // 2. Create 5 proposals
        for _ in 0..5 {
            client.propose(
                &accounts.user1,
                &target_id,
                &payload(&env),
                &DURATION,
                &soroban_sdk::Vec::new(&env),
                &None,
            );
        }
        assert_eq!(client.get_proposal_count(), 5);

        // 3. Test pagination bounds
        // Page 1: offset 0, limit 2 -> [p1, p2]
        let page1 = client.get_proposals(&0, &2);
        assert_eq!(page1.len(), 2);
        assert_eq!(page1.get(0).unwrap().proposal_id, 1);
        assert_eq!(page1.get(1).unwrap().proposal_id, 2);

        // Page 2: offset 2, limit 2 -> [p3, p4]
        let page2 = client.get_proposals(&2, &2);
        assert_eq!(page2.len(), 2);
        assert_eq!(page2.get(0).unwrap().proposal_id, 3);
        assert_eq!(page2.get(1).unwrap().proposal_id, 4);

        // Page 3: offset 4, limit 2 -> [p5]
        let page3 = client.get_proposals(&4, &2);
        assert_eq!(page3.len(), 1);
        assert_eq!(page3.get(0).unwrap().proposal_id, 5);

        // Past total count: offset 5, limit 2 -> []
        let past = client.get_proposals(&5, &2);
        assert_eq!(past.len(), 0);

        // Zero limit returns InvalidInput
        assert_eq!(
            client.try_get_proposals(&0, &0).unwrap_err().unwrap(),
            ForgeError::InvalidInput
        );

        // 4. Test has_voted
        // Before voting
        assert!(!client.has_voted(&1, &accounts.user2));

        // Vote on proposal 1
        client.vote(&1, &accounts.user2, &true);

        // After voting
        assert!(client.has_voted(&1, &accounts.user2));
        assert!(!client.has_voted(&1, &accounts.user1));

        // Query voting status on non-existent proposal ID
        assert_eq!(
            client
                .try_has_voted(&999, &accounts.user2)
                .unwrap_err()
                .unwrap(),
            ForgeError::NotFound
        );
    }

    #[test]
    fn proposals_by_proposer_are_indexed_and_cursor_paginated() {
        let (env, _token, _tc, _contract_id, client, accounts) = bonded_env!();
        let target_id = env.register(MockTarget, ());

        let empty = client.get_proposals_by_proposer(&accounts.validator, &0, &10);
        assert!(empty.proposal_ids.is_empty());
        assert_eq!(empty.next_cursor, None);

        let p1 = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        let p2 = client.propose(
            &accounts.user2,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        let p3 = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        let p4 = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );

        let single = client.get_proposals_by_proposer(&accounts.user2, &0, &10);
        assert_eq!(single.proposal_ids, soroban_sdk::vec![&env, p2]);
        assert_eq!(single.next_cursor, None);

        let first = client.get_proposals_by_proposer(&accounts.user1, &0, &2);
        assert_eq!(first.proposal_ids, soroban_sdk::vec![&env, p1, p3]);
        assert_eq!(first.next_cursor, Some(2));
        let second =
            client.get_proposals_by_proposer(&accounts.user1, &first.next_cursor.unwrap(), &2);
        assert_eq!(second.proposal_ids, soroban_sdk::vec![&env, p4]);
        assert_eq!(second.next_cursor, None);

        assert_eq!(
            client
                .try_get_proposals_by_proposer(
                    &accounts.user1,
                    &0,
                    &(MAX_PROPOSALS_BY_PROPOSER_PAGE_SIZE + 1),
                )
                .unwrap_err()
                .unwrap(),
            ForgeError::InvalidInput
        );
        assert_eq!(
            client
                .try_get_proposals_by_proposer(&accounts.user1, &0, &0)
                .unwrap_err()
                .unwrap(),
            ForgeError::InvalidInput
        );
    }

    #[test]
    fn voter_proposals_index_is_paginated_in_first_vote_order() {
        let (env, _token, _tc, _contract_id, client, accounts) = bonded_env!();
        let target = env.register(MockTarget, ());
        for _ in 0..4 {
            client.propose(
                &accounts.user1,
                &target,
                &payload(&env),
                &DURATION,
                &soroban_sdk::Vec::new(&env),
                &None,
            );
        }
        let voter = &accounts.user2;
        let empty = client.proposals_for_voter(voter, &0, &2);
        assert!(empty.ids.is_empty());
        assert_eq!(empty.total, 0);
        assert_eq!(empty.next_cursor, None);

        client.vote(&3, voter, &true);
        client.vote(&1, voter, &false);
        client.revise_vote(&3, voter, &false);
        assert!(client.try_vote(&3, voter, &true).is_err());
        client.vote(&4, voter, &true);
        client.vote(&2, &accounts.user3, &true);
        env.set_auths(&[]);

        let first = client.proposals_for_voter(voter, &0, &2);
        assert_eq!(first.ids, soroban_sdk::vec![&env, 3_u64, 1_u64]);
        assert_eq!(first.total, 3);
        assert_eq!(first.next_cursor, Some(2));
        let second = client.proposals_for_voter(voter, &first.next_cursor.unwrap(), &2);
        assert_eq!(second.ids, soroban_sdk::vec![&env, 4_u64]);
        assert_eq!(second.total, 3);
        assert_eq!(second.next_cursor, None);
        let other = client.proposals_for_voter(&accounts.user3, &0, &2);
        assert_eq!(other.ids, soroban_sdk::vec![&env, 2_u64]);
        assert_eq!(other.total, 1);
        let unknown = client.proposals_for_voter(&Address::generate(&env), &0, &2);
        assert!(unknown.ids.is_empty());
        assert_eq!(unknown.total, 0);
        for (cursor, limit) in [(0, 0), (3, 2), (u32::MAX, u32::MAX)] {
            let empty = client.proposals_for_voter(voter, &cursor, &limit);
            assert!(empty.ids.is_empty());
            assert_eq!(empty.total, 3);
            assert_eq!(empty.next_cursor, None);
        }
    }

    #[test]
    fn abstentions_do_not_count_against_a_supermajority() {
        let (env, _token, _tc, _contract_id, client, accounts, target) = fresh_bond!();
        client.set_supermajority_threshold(&Some(6_000));
        let propose = || {
            client.propose(
                &accounts.user1,
                &target,
                &payload(&env),
                &DURATION,
                &soroban_sdk::Vec::new(&env),
                &None,
            )
        };
        // Every vote cast for: 100% approval, however many abstain.
        let passes = propose();
        client.vote(&passes, &accounts.user2, &true);
        client.vote_abstain(&passes, &accounts.user3);
        client.vote_abstain(&passes, &accounts.validator);
        // An even split still fails with an abstention.
        let fails = propose();
        client.vote(&fails, &accounts.user2, &true);
        client.vote(&fails, &accounts.user3, &false);
        client.vote_abstain(&fails, &accounts.validator);

        env.ledger().set_timestamp(START + DURATION);
        client.execute(&passes);
        client.execute(&fails);
        assert_eq!(client.get_proposal(&passes).state, ProposalState::Succeeded);
        assert_eq!(client.get_proposal(&fails).state, ProposalState::Defeated);
    }

    #[test]
    fn abstaining_is_recorded_once_in_the_voter_history() {
        let (env, _token, _tc, _contract_id, client, accounts) = bonded_env!();
        let target = env.register(MockTarget, ());
        for _ in 0..2 {
            client.propose(
                &accounts.user1,
                &target,
                &payload(&env),
                &DURATION,
                &soroban_sdk::Vec::new(&env),
                &None,
            );
        }
        let voter = &accounts.user2;
        client.vote_abstain(&2, voter);
        client.vote(&1, voter, &true);
        client.revise_vote_abstain(&1, voter);

        let page = client.proposals_for_voter(voter, &0, &10);
        assert_eq!(page.ids, soroban_sdk::vec![&env, 2_u64, 1_u64]);
        assert_eq!(page.total, 2);
    }

    #[test]
    fn voter_proposals_page_clamps_limit() {
        let (env, _token, _tc, contract_id, client, accounts) = bonded_env!();
        let voter = accounts.user2;
        // Seed a large history directly to isolate pagination from proposal limits.
        env.as_contract(&contract_id, || {
            let mut ids = soroban_sdk::Vec::new(&env);
            for id in 1..=u64::from(MAX_VOTER_PAGE_SIZE) + 1 {
                ids.push_back(id);
            }
            env.storage()
                .persistent()
                .set(&DataKey::VoterProposals(voter.clone()), &ids);
        });
        let page = client.proposals_for_voter(&voter, &0, &u32::MAX);
        assert_eq!(page.ids.len(), MAX_VOTER_PAGE_SIZE);
        assert_eq!(page.next_cursor, Some(MAX_VOTER_PAGE_SIZE));
        assert_eq!(page.total, MAX_VOTER_PAGE_SIZE + 1);
        let last = client.proposals_for_voter(&voter, &page.next_cursor.unwrap(), &u32::MAX);
        assert_eq!(
            last.ids,
            soroban_sdk::vec![&env, u64::from(MAX_VOTER_PAGE_SIZE) + 1]
        );
        assert_eq!(last.next_cursor, None);
    }

    // -------------------------------------------------------------------
    // Proposal vote receipts (Issue 606)
    // -------------------------------------------------------------------

    #[test]
    fn vote_receipt_records_yes_direction_and_recorded_weight() {
        let (_env, client, accounts, proposal_id, _target_id) = setup!();
        let voter = accounts.user2.clone();
        assert_eq!(
            client.get_vote_receipt(&proposal_id, &voter),
            VoteReceipt {
                has_voted: false,
                support: None,
                weight: 0,
            }
        );

        client.vote(&proposal_id, &voter, &true);

        assert!(client.has_voted(&proposal_id, &voter));
        assert_eq!(
            client.get_vote_receipt(&proposal_id, &voter),
            VoteReceipt {
                has_voted: true,
                support: Some(true),
                weight: FUNDS,
            }
        );
        assert_eq!(client.get_proposal(&proposal_id).for_votes, FUNDS);
    }

    #[test]
    fn vote_receipt_records_no_direction() {
        let (_env, client, accounts, proposal_id, _target_id) = setup!();

        client.vote(&proposal_id, &accounts.user2, &false);

        assert_eq!(
            client.get_vote_receipt(&proposal_id, &accounts.user2),
            VoteReceipt {
                has_voted: true,
                support: Some(false),
                weight: FUNDS,
            }
        );
        assert_eq!(client.get_proposal(&proposal_id).against_votes, FUNDS);
    }

    #[test]
    fn vote_receipt_returns_no_vote_result_state_for_unvoted_and_unknown_accounts() {
        let (env, client, accounts, proposal_id, _target_id) = setup!();
        let unknown_account = Address::generate(&env);

        for voter in [&accounts.user1, &accounts.user2, &unknown_account] {
            assert_eq!(
                client.get_vote_receipt(&proposal_id, voter),
                VoteReceipt {
                    has_voted: false,
                    support: None,
                    weight: 0,
                },
                "no-vote receipt must be a result state, not an error"
            );
            assert!(!client.has_voted(&proposal_id, voter));
        }
    }

    #[test]
    fn vote_receipt_unknown_proposal_returns_not_found() {
        let (_env, client, accounts, _proposal_id, _target_id) = setup!();

        assert_eq!(
            client
                .try_get_vote_receipt(&999, &accounts.user2)
                .unwrap_err()
                .unwrap(),
            ForgeError::NotFound
        );
    }

    #[test]
    fn vote_receipt_weight_is_immutable_after_current_balance_changes() {
        let (env, token, token_client, _contract_id, client, accounts, target_id) = fresh_bond!();
        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        let voter = accounts.user2.clone();

        client.vote(&proposal_id, &voter, &true);
        let recorded = client.get_vote_receipt(&proposal_id, &voter);
        assert_eq!(recorded.weight, FUNDS);

        // Increase the voter's *current* balance. The receipt and the tally
        // must keep the weight that was recorded at vote time.
        StellarAssetClient::new(&env, &token).mint(&voter, &5_000);
        assert_eq!(token_client.balance(&voter), FUNDS + 5_000);

        assert_eq!(client.get_vote_receipt(&proposal_id, &voter), recorded);
        assert_eq!(client.get_proposal(&proposal_id).for_votes, FUNDS);
    }

    #[test]
    fn vote_receipts_are_independent_per_account_and_direction() {
        let (env, token, token_client, _contract_id, client, accounts, target_id) = fresh_bond!();
        StellarAssetClient::new(&env, &token).mint(&accounts.user2, &500);
        crate::vote_fixtures::lock_votes(&client, &accounts.user2);
        env.ledger().with_mut(|l| l.sequence_number += 1);
        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );

        client.vote(&proposal_id, &accounts.user2, &true);
        client.vote(&proposal_id, &accounts.user3, &false);

        assert_eq!(
            client.get_vote_receipt(&proposal_id, &accounts.user2),
            VoteReceipt {
                has_voted: true,
                support: Some(true),
                weight: token_client.balance(&accounts.user2),
            }
        );
        assert_eq!(
            client.get_vote_receipt(&proposal_id, &accounts.user3),
            VoteReceipt {
                has_voted: true,
                support: Some(false),
                weight: token_client.balance(&accounts.user3),
            }
        );
        assert_eq!(
            client.get_vote_receipt(&proposal_id, &accounts.validator),
            VoteReceipt {
                has_voted: false,
                support: None,
                weight: 0,
            }
        );
    }

    #[test]
    fn vote_receipt_query_does_not_mutate_proposal_vote_or_ttl_storage() {
        let (env, _token, _token_client, contract_id, client, accounts, target_id) = fresh_bond!();
        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.vote(&proposal_id, &accounts.user2, &true);

        let proposal_before = client.get_proposal(&proposal_id);
        let receipt_before = client.get_vote_receipt(&proposal_id, &accounts.user2);
        let voted_before = client.has_voted(&proposal_id, &accounts.user2);
        let count_before = client.get_proposal_count();
        let sequence_before = env.ledger().sequence();
        let events_before = env.events().all().events().len();
        let ttl_before = env.as_contract(&contract_id, || env.storage().instance().get_ttl());

        let receipt_after = client.get_vote_receipt(&proposal_id, &accounts.user2);

        assert_eq!(receipt_after, receipt_before);
        assert_eq!(client.get_proposal(&proposal_id), proposal_before);
        assert_eq!(
            client.has_voted(&proposal_id, &accounts.user2),
            voted_before
        );
        assert_eq!(client.get_proposal_count(), count_before);
        assert_eq!(env.ledger().sequence(), sequence_before);
        assert_eq!(
            env.events().all().events().len(),
            events_before,
            "vote receipt query emitted an event"
        );
        assert_eq!(
            env.as_contract(&contract_id, || env.storage().instance().get_ttl()),
            ttl_before,
            "vote receipt query changed TTL"
        );
    }

    // -------------------------------------------------------------------
    // Proposal bonds — configuration (Issue 142)
    // -------------------------------------------------------------------

    #[test]
    fn configure_bond_rejects_non_positive_amount() {
        let (env, client, accounts, _target_id) = unbonded!();
        let token = Address::generate(&env);

        let err = client
            .try_configure_bond(&token, &0, &accounts.deployer)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::InvalidInput);
        let err = client
            .try_configure_bond(&token, &-1, &accounts.deployer)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::InvalidInput);

        // A rejected configuration writes nothing: still unconfigured, so
        // `propose` stays shut rather than free.
        assert_eq!(
            client.try_get_bond_config().unwrap_err().unwrap(),
            ForgeError::NotInitialized
        );
    }

    #[test]
    fn configure_bond_is_one_time() {
        let (env, client, accounts, _target_id) = unbonded!();
        let token = Address::generate(&env);
        client.configure_bond(&token, &BOND, &accounts.deployer);

        let err = client
            .try_configure_bond(&token, &(BOND * 2), &accounts.arbiter)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::AlreadyInitialized);

        // The first configuration wins and is what every read returns.
        let config = client.get_bond_config();
        assert_eq!(config.token, token);
        assert_eq!(config.amount, BOND);
        assert_eq!(config.treasury, accounts.deployer);
    }

    #[test]
    fn get_config_summary_matches_getters_and_does_not_extend_ttl() {
        let env = Env::default();
        env.mock_all_auths();

        let contract_id = env.register(DaoGovernance, (&Address::generate(&env),));
        let client = SorobanForgeDaoGovernanceClient::new(&env, &contract_id);
        let token = Address::generate(&env);
        let treasury = Address::generate(&env);
        let gov = Address::generate(&env);

        client.initialize(&token);

        let initial = client.get_config_summary();
        assert_eq!(initial.governance_token, Some(token.clone()));
        assert_eq!(initial.governance, None);
        assert_eq!(initial.policy, client.get_governance_policy());
        assert!(!initial.bond_configured);
        assert_eq!(initial.bond_token, None);
        assert_eq!(initial.bond_amount, 0);
        assert_eq!(initial.bond_treasury, None);
        assert!(client.try_get_bond_config().is_err());

        client.configure_bond(&token, &250, &treasury);
        client.set_governance_address(&gov);
        assert_eq!(client.get_config_summary().governance, None);
        client.accept_governance_address(&gov);
        client.set_governance_policy(&6_000, &100, &3_600);

        // Advance ledger sequence so any implicit TTL bump would be observable.
        let before_summary = client.get_config_summary();
        let bond = client.get_bond_config();
        assert_eq!(before_summary.governance_token, Some(token.clone()));
        assert_eq!(before_summary.governance, Some(gov.clone()));
        assert_eq!(before_summary.policy, client.get_governance_policy());
        assert!(before_summary.bond_configured);
        assert_eq!(before_summary.bond_token, Some(bond.token));
        assert_eq!(before_summary.bond_amount, bond.amount);
        assert_eq!(before_summary.bond_treasury, Some(bond.treasury));

        env.ledger().with_mut(|l| l.sequence_number += 50_000);
        let ttl_before = env.as_contract(&contract_id, || env.storage().instance().get_ttl());
        let _ = client.get_config_summary();
        let ttl_after = env.as_contract(&contract_id, || env.storage().instance().get_ttl());
        assert_eq!(ttl_before, ttl_after);
    }

    #[test]
    fn get_bond_config_requires_configuration() {
        let (_env, client, _accounts, _target_id) = unbonded!();
        assert_eq!(
            client.try_get_bond_config().unwrap_err().unwrap(),
            ForgeError::NotInitialized
        );
    }

    #[test]
    fn propose_without_bond_configuration_is_rejected() {
        let (env, client, accounts, target_id) = unbonded!();
        let err = client
            .try_propose(
                &accounts.user1,
                &target_id,
                &payload(&env),
                &DURATION,
                &soroban_sdk::Vec::new(&env),
                &None,
            )
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::NotInitialized);
        // No record, no counter: an unconfigured contract is unusable, not
        // spam-prone.
        assert_eq!(client.get_proposal_count(), 0);
        assert_eq!(
            client.try_get_proposal(&1).unwrap_err().unwrap(),
            ForgeError::NotFound
        );
    }

    // -------------------------------------------------------------------
    // Proposal bonds — posting the bond (transfer-before-state)
    // -------------------------------------------------------------------

    #[test]
    fn propose_pulls_the_bond_into_contract_custody() {
        let (env, _token, tc, contract_id, client, accounts, target_id) = fresh_bond!();
        assert_eq!(tc.balance(&accounts.user1), FUNDS);
        assert_eq!(crate::vote_fixtures::bond_custody(&tc, &contract_id), 0);

        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );

        assert_eq!(tc.balance(&accounts.user1), FUNDS - BOND);
        assert_eq!(crate::vote_fixtures::bond_custody(&tc, &contract_id), BOND);
        assert_eq!(bond_held(&env, &contract_id), BOND);

        let proposal = client.get_proposal(&proposal_id);
        assert_eq!(proposal.bond_state, BondState::Posted);
        assert_eq!(proposal.bond_amount, BOND);
        assert_eq!(proposal.bond_token, client.get_bond_config().token);
    }

    #[test]
    fn propose_fails_without_bond_balance_and_leaves_no_proposal() {
        let (env, token, tc, contract_id, client, _accounts, target_id) = fresh_bond!();
        // A proposer funded just below the bond: the pull must fail.
        let poor = Address::generate(&env);
        StellarAssetClient::new(&env, &token).mint(&poor, &(BOND - 1));

        let err = client
            .try_propose(
                &poor,
                &target_id,
                &payload(&env),
                &DURATION,
                &soroban_sdk::Vec::new(&env),
                &None,
            )
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::TokenTransferFailed);

        // Transfer-before-state: no record, no id, no custody, no event-side
        // state either — the whole invocation reverted.
        assert_eq!(client.get_proposal_count(), 0);
        assert_eq!(
            client.try_get_proposal(&1).unwrap_err().unwrap(),
            ForgeError::NotFound
        );
        assert_eq!(bond_held(&env, &contract_id), 0);
        assert_eq!(crate::vote_fixtures::bond_custody(&tc, &contract_id), 0);
        assert_eq!(tc.balance(&poor), BOND - 1);
    }

    #[test]
    fn propose_rejects_when_custody_total_would_overflow_i128() {
        let (env, _token, tc, contract_id, client, accounts, target_id) = fresh_bond!();
        // Push the running custody total to the i128 boundary; the next
        // post would wrap, so it must be rejected instead.
        set_bond_held(&env, &contract_id, i128::MAX);

        let err = client
            .try_propose(
                &accounts.user1,
                &target_id,
                &payload(&env),
                &DURATION,
                &soroban_sdk::Vec::new(&env),
                &None,
            )
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::ArithmeticOverflow);

        assert_eq!(client.get_proposal_count(), 0);
        assert_eq!(
            client.try_get_proposal(&1).unwrap_err().unwrap(),
            ForgeError::NotFound
        );
        assert_eq!(bond_held(&env, &contract_id), i128::MAX);
        assert_eq!(crate::vote_fixtures::bond_custody(&tc, &contract_id), 0);
        assert_eq!(tc.balance(&accounts.user1), FUNDS);
    }

    // -------------------------------------------------------------------
    // Proposal bonds — terminal outcomes (refund / forfeit)
    // -------------------------------------------------------------------

    #[test]
    fn executed_proposal_refunds_the_bond() {
        let (env, _token, tc, contract_id, client, accounts, target_id) = fresh_bond!();
        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.vote(&proposal_id, &accounts.user2, &true);

        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&proposal_id); // Active -> Succeeded
                                      // Not terminal yet: the bond stays in custody.
        assert_eq!(crate::vote_fixtures::bond_custody(&tc, &contract_id), BOND);
        assert_eq!(tc.balance(&accounts.user1), FUNDS - BOND);

        client.execute(&proposal_id); // Succeeded -> Executed, bond refunded
        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Executed
        );
        assert_eq!(
            client.get_proposal(&proposal_id).bond_state,
            BondState::Refunded
        );
        assert_eq!(tc.balance(&accounts.user1), FUNDS);
        assert_eq!(crate::vote_fixtures::bond_custody(&tc, &contract_id), 0);
        assert_eq!(bond_held(&env, &contract_id), 0);
    }

    #[test]
    fn cancelled_proposal_refunds_the_bond() {
        let (env, _token, tc, contract_id, client, accounts, target_id) = fresh_bond!();
        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        assert_eq!(crate::vote_fixtures::bond_custody(&tc, &contract_id), BOND);

        client.cancel_proposal(&proposal_id, &accounts.user1);
        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Cancelled
        );
        assert_eq!(
            client.get_proposal(&proposal_id).bond_state,
            BondState::Refunded
        );
        assert_eq!(tc.balance(&accounts.user1), FUNDS);
        assert_eq!(crate::vote_fixtures::bond_custody(&tc, &contract_id), 0);
        assert_eq!(bond_held(&env, &contract_id), 0);

        // The cancelled state gates a second payout.
        let err = client
            .try_cancel_proposal(&proposal_id, &accounts.user1)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::InvalidInput);
        assert_eq!(tc.balance(&accounts.user1), FUNDS);
        assert_eq!(crate::vote_fixtures::bond_custody(&tc, &contract_id), 0);
    }

    #[test]
    fn defeated_proposal_forfeits_the_bond_to_the_treasury() {
        let (env, _token, tc, contract_id, client, accounts, target_id) = fresh_bond!();
        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.vote(&proposal_id, &accounts.user2, &false);

        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&proposal_id); // Active -> Defeated, bond forfeited

        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Defeated
        );
        assert_eq!(
            client.get_proposal(&proposal_id).bond_state,
            BondState::Forfeited
        );
        // The proposer keeps nothing back; the treasury takes the bond.
        assert_eq!(tc.balance(&accounts.user1), FUNDS - BOND);
        assert_eq!(tc.balance(&accounts.deployer), BOND);
        assert_eq!(crate::vote_fixtures::bond_custody(&tc, &contract_id), 0);
        assert_eq!(bond_held(&env, &contract_id), 0);
    }

    #[test]
    fn bond_conservation_holds_across_every_terminal_path() {
        let (env, _token, tc, contract_id, client, accounts, target_id) = fresh_bond!();

        // One proposal per terminal path: executed (refund), cancelled
        // (refund), defeated (forfeit).
        let executed = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        let cancelled = client.propose(
            &accounts.user2,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.cancel_proposal(&cancelled, &accounts.user2); // refund
        let defeated = client.propose(
            &accounts.user3,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.vote(&executed, &accounts.user2, &true);
        client.vote(&defeated, &accounts.user2, &false);

        // Baseline after posting and cancel: two bonds in custody (executed and defeated).
        assert_eq!(
            crate::vote_fixtures::bond_custody(&tc, &contract_id),
            BOND * 2
        );
        assert_eq!(bond_held(&env, &contract_id), BOND * 2);

        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&executed); // Active -> Succeeded
        client.execute(&executed); // Succeeded -> Executed (refund)
        client.execute(&defeated); // Active -> Defeated (forfeit)

        // Exact per-path deltas from the posted baseline:
        assert_eq!(
            client.get_proposal(&executed).bond_state,
            BondState::Refunded
        );
        assert_eq!(
            client.get_proposal(&cancelled).bond_state,
            BondState::Refunded
        );
        assert_eq!(
            client.get_proposal(&defeated).bond_state,
            BondState::Forfeited
        );
        assert_eq!(tc.balance(&accounts.user1), FUNDS); // refund: back to start
        assert_eq!(tc.balance(&accounts.user2), FUNDS); // refund: back to start
        assert_eq!(tc.balance(&accounts.user3), FUNDS - BOND); // forfeited
        assert_eq!(tc.balance(&accounts.deployer), BOND); // treasury's cut
        assert_eq!(tc.balance(&accounts.validator), FUNDS); // untouched
        assert_eq!(crate::vote_fixtures::bond_custody(&tc, &contract_id), 0);
        assert_eq!(bond_held(&env, &contract_id), 0);

        // Conservation: nothing minted, nothing burned — the four funded
        // accounts plus treasury plus contract still sum to the mint.
        let total = tc.balance(&accounts.user1)
            + tc.balance(&accounts.user2)
            + tc.balance(&accounts.user3)
            + tc.balance(&accounts.validator)
            + tc.balance(&accounts.deployer)
            + crate::vote_fixtures::bond_custody(&tc, &contract_id);
        assert_eq!(total, FUNDS * 4);
    }

    #[test]
    fn bond_cannot_be_released_twice() {
        let (env, _token, tc, contract_id, client, accounts, target_id) = fresh_bond!();
        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.vote(&proposal_id, &accounts.user2, &true);
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&proposal_id); // Active -> Succeeded
        client.execute(&proposal_id); // Succeeded -> Executed (refund paid)

        assert_eq!(crate::vote_fixtures::bond_custody(&tc, &contract_id), 0);
        assert_eq!(tc.balance(&accounts.user1), FUNDS);

        // Every further release attempt is state-gated and moves nothing.
        let err = client.try_execute(&proposal_id).unwrap_err().unwrap();
        assert_eq!(err, ForgeError::InvalidInput);
        let err = client
            .try_cancel_proposal(&proposal_id, &accounts.user1)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::InvalidInput);
        assert_eq!(crate::vote_fixtures::bond_custody(&tc, &contract_id), 0);
        assert_eq!(tc.balance(&accounts.user1), FUNDS);
        assert_eq!(bond_held(&env, &contract_id), 0);
        assert_eq!(
            client.get_proposal(&proposal_id).bond_state,
            BondState::Refunded
        );
    }

    #[test]
    fn failed_bond_refund_reverts_the_whole_execution() {
        let (env, _token, tc, contract_id, client, accounts, target_id) = fresh_bond!();
        let mock_target = MockTargetClient::new(&env, &target_id);
        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.vote(&proposal_id, &accounts.user2, &true);
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&proposal_id); // Active -> Succeeded, bond still held
        assert_eq!(mock_target.count(), 0);

        // Inflate the recorded bond past custody so the refund cannot pay.
        tamper_bond_amount(&env, &contract_id, proposal_id, BOND + 1);

        let err = client.try_execute(&proposal_id).unwrap_err().unwrap();
        assert_eq!(err, ForgeError::TokenTransferFailed);

        // The failure surfaces with the proposal untouched — and the target
        // dispatch that preceded the refund is rolled back with it.
        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Succeeded
        );
        assert_eq!(
            client.get_proposal(&proposal_id).bond_state,
            BondState::Posted
        );
        assert_eq!(mock_target.count(), 0);
        assert_eq!(crate::vote_fixtures::bond_custody(&tc, &contract_id), BOND);
        assert_eq!(tc.balance(&accounts.user1), FUNDS - BOND);
        assert_eq!(bond_held(&env, &contract_id), BOND);
    }

    #[test]
    fn bond_release_underflow_is_arithmetic_overflow_and_changes_nothing() {
        let (env, _token, tc, contract_id, client, accounts, target_id) = fresh_bond!();
        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        assert_eq!(bond_held(&env, &contract_id), BOND);

        // Drive the custody total to the i128 boundary: the release's
        // checked_sub would fall below i128::MIN, so the defeat path must
        // reject the arithmetic before any transfer or state write.
        set_bond_held(&env, &contract_id, i128::MIN);
        assert_eq!(bond_held(&env, &contract_id), i128::MIN);

        env.ledger().set_timestamp(START + DURATION + 1);
        let err = client.try_execute(&proposal_id).unwrap_err().unwrap(); // defeat path
        assert_eq!(err, ForgeError::ArithmeticOverflow);

        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Active
        );
        assert_eq!(
            client.get_proposal(&proposal_id).bond_state,
            BondState::Posted
        );
        assert_eq!(bond_held(&env, &contract_id), i128::MIN);
        assert_eq!(crate::vote_fixtures::bond_custody(&tc, &contract_id), BOND);
        assert_eq!(tc.balance(&accounts.deployer), 0); // nothing forfeited
        assert_eq!(tc.balance(&accounts.user1), FUNDS - BOND);
    }

    #[test]
    fn cancel_emits_a_bond_release_event() {
        use soroban_sdk::xdr::{self, ScVal};

        let (env, token, _tc, contract_id, client, accounts, target_id) = fresh_bond!();
        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );

        client.cancel_proposal(&proposal_id, &accounts.user1);
        // Cancellation emits no state event today; its bond release is the
        // observable, preceded by the refund transfer out of custody.
        assert_eq!(env.events().all().events().len(), 2); // transfer + 1
        assert_transfer_event(&env, &contract_id, &accounts.user1, BOND);
        let events = dao_events(&env, &contract_id);
        assert_eq!(events.len(), 1);
        let event = &events[0];
        let xdr::ContractEventBody::V0(body) = &event.body;
        assert_eq!(
            body.topics.first().unwrap(),
            &ScVal::Symbol("bond_released".try_into().unwrap())
        );
        assert_eq!(body.topics.get(1).unwrap(), &ScVal::U64(proposal_id));
        assert_bond_released(
            &env,
            &contract_id,
            proposal_id,
            &token,
            BOND,
            &accounts.user1,
            false,
        );
    }

    /// Ids returned by the status query over a wide page, as a plain `std` vec.
    fn ids_by_status(
        client: &SorobanForgeDaoGovernanceClient<'_>,
        state: ProposalState,
    ) -> std::vec::Vec<u64> {
        client
            .get_proposal_ids_by_status(&state, &0, &100)
            .iter()
            .collect()
    }

    #[test]
    fn proposal_ids_by_status_cover_every_state_and_follow_time() {
        let (env, _token, _token_client, contract_id, client, accounts, target_id) = fresh_bond!();
        let propose = |who: &Address| {
            client.propose(
                who,
                &target_id,
                &payload(&env),
                &DURATION,
                &soroban_sdk::Vec::new(&env),
                &None,
            )
        };
        let active_id = propose(&accounts.user1);
        let succeeded_id = propose(&accounts.user1);
        let defeated_id = propose(&accounts.user2);
        let executed_id = propose(&accounts.user2);
        let cancelled_id = propose(&accounts.user3);
        let queued_id = propose(&accounts.user3);

        client.vote(&succeeded_id, &accounts.user2, &true);
        client.vote(&defeated_id, &accounts.user3, &false);
        client.vote(&executed_id, &accounts.user3, &true);
        client.cancel_proposal(&cancelled_id, &accounts.user3);
        // `Queued` is reserved and no entrypoint reaches it yet, so write the
        // state directly to prove the filter handles it.
        env.as_contract(&contract_id, || {
            let key = DataKey::Proposal(queued_id);
            let mut proposal: Proposal = env.storage().persistent().get(&key).unwrap();
            proposal.state = ProposalState::Queued;
            env.storage().persistent().set(&key, &proposal);
        });

        let open = std::vec![active_id, succeeded_id, defeated_id, executed_id];
        assert_eq!(ids_by_status(&client, ProposalState::Active), open);
        assert_eq!(
            ids_by_status(&client, ProposalState::Succeeded),
            std::vec::Vec::<u64>::new()
        );
        assert_eq!(
            ids_by_status(&client, ProposalState::Defeated),
            std::vec::Vec::<u64>::new()
        );
        assert_eq!(
            ids_by_status(&client, ProposalState::Executed),
            std::vec::Vec::<u64>::new()
        );
        assert_eq!(
            ids_by_status(&client, ProposalState::Cancelled),
            std::vec![cancelled_id]
        );
        assert_eq!(
            ids_by_status(&client, ProposalState::Queued),
            std::vec![queued_id]
        );

        // Voting closes, but nobody has finalised yet: the status view still
        // reports Active, and the query must agree with it.
        env.ledger().set_timestamp(START + DURATION + 1);
        assert_eq!(ids_by_status(&client, ProposalState::Active), open);
        for id in 1..=6u64 {
            let state = client.get_proposal_status(&id).state;
            assert!(ids_by_status(&client, state).contains(&id));
        }

        client.execute(&succeeded_id);
        client.execute(&defeated_id);
        client.execute(&executed_id);
        client.execute(&executed_id);

        assert_eq!(
            ids_by_status(&client, ProposalState::Active),
            std::vec![active_id]
        );
        assert_eq!(
            ids_by_status(&client, ProposalState::Succeeded),
            std::vec![succeeded_id]
        );
        assert_eq!(
            ids_by_status(&client, ProposalState::Defeated),
            std::vec![defeated_id]
        );
        assert_eq!(
            ids_by_status(&client, ProposalState::Executed),
            std::vec![executed_id]
        );
        assert_eq!(
            ids_by_status(&client, ProposalState::Cancelled),
            std::vec![cancelled_id]
        );
        assert_eq!(
            ids_by_status(&client, ProposalState::Queued),
            std::vec![queued_id]
        );
    }

    #[test]
    fn proposal_ids_by_status_pages_are_bounded_and_validated() {
        let (env, _token, _token_client, _contract_id, client, accounts, target_id) = fresh_bond!();
        assert_eq!(
            ids_by_status(&client, ProposalState::Active),
            std::vec::Vec::<u64>::new()
        );
        for _ in 0..5 {
            client.propose(
                &accounts.user1,
                &target_id,
                &payload(&env),
                &DURATION,
                &soroban_sdk::Vec::new(&env),
                &None,
            );
        }
        let page = |state: ProposalState, offset: u32, limit: u32| -> std::vec::Vec<u64> {
            client
                .get_proposal_ids_by_status(&state, &offset, &limit)
                .iter()
                .collect()
        };

        assert_eq!(page(ProposalState::Active, 0, 2), std::vec![1, 2]);
        assert_eq!(page(ProposalState::Active, 2, 2), std::vec![3, 4]);
        assert_eq!(page(ProposalState::Active, 4, 2), std::vec![5]);
        assert_eq!(
            page(ProposalState::Active, 5, 2),
            std::vec::Vec::<u64>::new()
        );
        assert_eq!(
            page(ProposalState::Active, u32::MAX, 2),
            std::vec::Vec::<u64>::new()
        );
        assert_eq!(
            page(ProposalState::Active, 0, u32::MAX),
            std::vec![1, 2, 3, 4, 5]
        );

        // The page bounds the ids examined, not the ids returned: a window
        // that holds non-matching proposals is shorter than `limit`.
        client.cancel_proposal(&2, &accounts.user1);
        client.cancel_proposal(&3, &accounts.user1);
        assert_eq!(page(ProposalState::Active, 0, 3), std::vec![1]);
        assert_eq!(page(ProposalState::Active, 3, 3), std::vec![4, 5]);
        assert_eq!(page(ProposalState::Cancelled, 0, 3), std::vec![2, 3]);

        let err = client
            .try_get_proposal_ids_by_status(&ProposalState::Active, &0, &0)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::InvalidInput);

        let events_before = env.events().all().events().len();
        let sequence_before = env.ledger().sequence();
        let _ = page(ProposalState::Active, 0, 5);
        assert_eq!(env.events().all().events().len(), events_before);
        assert_eq!(env.ledger().sequence(), sequence_before);
    }

    /// A 20-day voting period, and its length in 5-second ledgers.
    const LONG_VOTE: u64 = 20 * 86_400;
    const LONG_VOTE_LEDGERS: u32 = 345_600;

    #[test]
    fn ttl_boundary_instance_and_proposal_ttl_cover_long_voting_period() {
        let (env, _token, _token_client, contract_id, client, accounts, target_id) = fresh_bond!();
        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &LONG_VOTE,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.vote(&proposal_id, &accounts.user2, &true);

        let (proposal_ttl, instance_ttl) = env.as_contract(&contract_id, || {
            (
                env.storage()
                    .persistent()
                    .get_ttl(&DataKey::Proposal(proposal_id)),
                env.storage().instance().get_ttl(),
            )
        });
        assert!(
            proposal_ttl >= LONG_VOTE_LEDGERS,
            "proposal TTL {proposal_ttl} is shorter than the voting period"
        );
        assert!(
            instance_ttl >= LONG_VOTE_LEDGERS,
            "instance TTL {instance_ttl} (receipts, snapshots) is shorter than the voting period"
        );
    }

    #[test]
    fn ttl_boundary_touch_extends_proposal_past_original_expiry() {
        let (env, _token, _token_client, contract_id, client, accounts, target_id) = fresh_bond!();
        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.vote(&proposal_id, &accounts.user2, &true);

        let key = DataKey::Proposal(proposal_id);
        let initial_ttl =
            env.as_contract(&contract_id, || env.storage().persistent().get_ttl(&key));
        let original_live_until = env.ledger().sequence() + initial_ttl;

        // Last ledger before the configured TTL elapses: still readable.
        env.ledger().set_sequence_number(original_live_until - 1);
        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Active
        );

        client.touch_ttl(&proposal_id);
        let extended_ttl =
            env.as_contract(&contract_id, || env.storage().persistent().get_ttl(&key));
        assert_eq!(extended_ttl, soroban_forge_shared_utils::BUMP_AMOUNT);

        // Past the original expiry the keeper-extended entry is still there.
        env.ledger().set_sequence_number(original_live_until + 1);
        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Active
        );
        assert!(client.has_voted(&proposal_id, &accounts.user2));
    }

    #[test]
    fn ttl_boundary_receipts_and_snapshots_readable_across_idle_voting_period() {
        let (env, _token, _token_client, _contract_id, client, accounts, target_id) = fresh_bond!();
        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &LONG_VOTE,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.vote(&proposal_id, &accounts.user2, &true);

        let start_sequence = env.ledger().sequence();
        let vote_snapshot = client.get_vote_snapshot(&proposal_id, &accounts.user2);
        let proposal_snapshot = client.get_proposal_snapshot(&proposal_id);
        let assert_readable = || {
            assert_eq!(client.get_proposal(&proposal_id).proposal_id, proposal_id);
            assert!(client.has_voted(&proposal_id, &accounts.user2));
            let receipt = client.get_vote_receipt(&proposal_id, &accounts.user2);
            assert!(receipt.has_voted);
            assert_eq!(receipt.support, Some(true));
            assert_eq!(receipt.weight, FUNDS);
            assert_eq!(
                client.get_vote_snapshot(&proposal_id, &accounts.user2),
                vote_snapshot
            );
            let current = client.get_proposal_snapshot(&proposal_id);
            assert_eq!(current.snapshot_ledger, proposal_snapshot.snapshot_ledger);
            assert_eq!(
                current.snapshot_timestamp,
                proposal_snapshot.snapshot_timestamp
            );
        };

        // No activity at all: jump to the last ledger of the open vote ...
        env.ledger()
            .set_sequence_number(start_sequence + LONG_VOTE_LEDGERS - 1);
        env.ledger().set_timestamp(START + LONG_VOTE - 1);
        assert_readable();

        // ... and to just after it has closed.
        env.ledger()
            .set_sequence_number(start_sequence + LONG_VOTE_LEDGERS + 1);
        env.ledger().set_timestamp(START + LONG_VOTE + 1);
        assert_readable();
    }

    #[test]
    fn touch_ttl_extends_and_keeps_state_intact() {
        let (env, _token, _tc, _contract_id, client, accounts, target_id) = fresh_bond!();
        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        assert_eq!(client.touch_ttl(&proposal_id), ());
        let proposal = client.get_proposal(&proposal_id);
        assert_eq!(proposal.proposal_id, proposal_id);
        assert_eq!(proposal.state, ProposalState::Active);
    }

    #[test]
    fn touch_ttl_unknown_proposal_returns_not_found() {
        let (_env, _token, _tc, _contract_id, client, _accounts, _target_id) = fresh_bond!();
        let err = client.try_touch_ttl(&999).unwrap_err().unwrap();
        assert_eq!(err, ForgeError::NotFound);
    }

    #[test]
    fn proposal_cap_is_unlimited_by_default_and_enforced_at_boundary() {
        let (env, _token, _tc, _contract_id, client, accounts, target_id) = fresh_bond!();
        assert_eq!(client.get_max_open_proposals(), None);
        assert_eq!(client.get_active_proposal_count(&accounts.user1), 0);

        for _ in 0..6 {
            client.propose(
                &accounts.user1,
                &target_id,
                &payload(&env),
                &DURATION,
                &soroban_sdk::Vec::new(&env),
                &None,
            );
        }
        assert_eq!(client.get_active_proposal_count(&accounts.user1), 6);

        client.set_max_open_proposals(&Some(7));
        assert_eq!(client.get_max_open_proposals(), Some(7));

        client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        assert_eq!(client.get_active_proposal_count(&accounts.user1), 7);

        // The configured boundary allows exactly seven proposals and rejects the next.
        let err = client
            .try_propose(
                &accounts.user1,
                &target_id,
                &payload(&env),
                &DURATION,
                &soroban_sdk::Vec::new(&env),
                &None,
            )
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::ProposerCooldown);

        // Another proposer is unaffected by user1's limit.
        assert_eq!(client.get_active_proposal_count(&accounts.user2), 0);
        let id_u2 = client.propose(
            &accounts.user2,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        assert_eq!(client.get_active_proposal_count(&accounts.user2), 1);
        assert!(id_u2 > 0);

        client.set_max_open_proposals(&None);
        assert_eq!(client.get_max_open_proposals(), None);
        let id_u1 = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        assert!(id_u1 > 0);
    }

    #[test]
    fn finalized_cancelled_and_expired_proposals_release_slots() {
        let (env, _token, _tc, _contract_id, client, accounts, target_id) = fresh_bond!();
        client.set_max_open_proposals(&Some(1));

        // A passed proposal is finalized on the first execute call; its slot
        // is free and successful target dispatch must not decrement it twice.
        let finalized = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.vote(&finalized, &accounts.user2, &true);
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&finalized);
        assert_eq!(
            client.get_proposal(&finalized).state,
            ProposalState::Succeeded
        );
        assert_eq!(client.get_active_proposal_count(&accounts.user1), 0);
        client.execute(&finalized);
        assert_eq!(
            client.get_proposal(&finalized).state,
            ProposalState::Executed
        );
        assert_eq!(client.get_active_proposal_count(&accounts.user1), 0);

        // Cancellation returns the slot immediately.
        let cancelled = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.cancel_proposal(&cancelled, &accounts.user1);
        assert_eq!(
            client.get_proposal(&cancelled).state,
            ProposalState::Cancelled
        );
        assert_eq!(client.get_active_proposal_count(&accounts.user1), 0);

        // A proposal that expires without a majority is finalized as Defeated
        // and also releases the slot.
        let expired = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        env.ledger().set_timestamp(START + 2 * DURATION + 2);
        client.execute(&expired);
        assert_eq!(client.get_proposal(&expired).state, ProposalState::Defeated);
        assert_eq!(client.get_active_proposal_count(&accounts.user1), 0);

        let next = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        assert!(next > expired);
        assert_eq!(client.get_active_proposal_count(&accounts.user1), 1);
    }

    // ------------------------------------------------------------------
    // Quorum, voting-window, and terminal-state boundaries
    //
    // Each test isolates one lifecycle rule and asserts both the resulting
    // proposal record and any external side effects (target dispatch), so a
    // regression names the boundary it broke.
    // ------------------------------------------------------------------

    /// Below the required strict majority: the proposal is defeated, no
    /// dispatch happens, and the tally is preserved.
    #[test]
    fn quorum_below_majority_is_defeated_without_dispatch() {
        let (env, client, accounts, proposal_id, target_id) = setup!();
        let target = MockTargetClient::new(&env, &target_id);

        client.vote(&proposal_id, &accounts.user2, &false);
        client.vote(&proposal_id, &accounts.user3, &true);
        client.vote(&proposal_id, &accounts.validator, &false);
        let before = client.get_proposal(&proposal_id);
        assert!(before.for_votes < before.against_votes);

        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&proposal_id);

        let after = client.get_proposal(&proposal_id);
        assert_eq!(after.state, ProposalState::Defeated);
        assert_eq!(after.for_votes, before.for_votes);
        assert_eq!(after.against_votes, before.against_votes);
        assert_eq!(target.count(), 0, "defeated proposal must not dispatch");
    }

    /// Exactly at the threshold: a tie does not meet the strict majority,
    /// so the proposal is defeated and stays non-executable.
    #[test]
    fn quorum_exactly_at_tie_is_defeated_and_never_executes() {
        let (env, client, accounts, proposal_id, target_id) = setup!();
        let target = MockTargetClient::new(&env, &target_id);

        client.vote(&proposal_id, &accounts.user2, &true);
        client.vote(&proposal_id, &accounts.user3, &false);
        let before = client.get_proposal(&proposal_id);
        assert_eq!(before.for_votes, before.against_votes);

        env.ledger().set_timestamp(START + DURATION);
        client.execute(&proposal_id);
        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Defeated
        );
        assert_eq!(target.count(), 0);

        assert_eq!(
            client.try_execute(&proposal_id).unwrap_err().unwrap(),
            ForgeError::InvalidInput
        );
        assert_eq!(target.count(), 0);
    }

    /// Above the threshold: finalisation succeeds and dispatch happens
    /// exactly once, after which the proposal is terminal.
    #[test]
    fn quorum_above_majority_finalises_and_dispatches_once() {
        let (env, client, accounts, proposal_id, target_id) = setup!();
        let target = MockTargetClient::new(&env, &target_id);

        client.vote(&proposal_id, &accounts.user2, &true);
        client.vote(&proposal_id, &accounts.user3, &true);
        client.vote(&proposal_id, &accounts.validator, &false);
        let before = client.get_proposal(&proposal_id);
        assert!(before.for_votes > before.against_votes);

        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&proposal_id);
        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Succeeded
        );
        assert_eq!(target.count(), 0, "finalisation alone must not dispatch");

        client.execute(&proposal_id);
        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Executed
        );
        assert_eq!(target.count(), 1);
    }

    /// Voting is open until the deadline: the last ledger before
    /// `voting_ends` is accepted, while the deadline ledger and any later
    /// ledger are rejected with the tally untouched.
    #[test]
    fn voting_window_accepts_last_ledger_before_deadline_only() {
        let (env, client, accounts, proposal_id, _target_id) = setup!();

        env.ledger().set_timestamp(START + DURATION - 1);
        client.vote(&proposal_id, &accounts.user2, &true);
        let after_last = client.get_proposal(&proposal_id);
        assert_eq!(after_last.for_votes, FUNDS);

        for timestamp in [START + DURATION, START + DURATION + 1] {
            env.ledger().set_timestamp(timestamp);
            assert_eq!(
                client
                    .try_vote(&proposal_id, &accounts.user3, &false)
                    .unwrap_err()
                    .unwrap(),
                ForgeError::DeadlineReached
            );
            let unchanged = client.get_proposal(&proposal_id);
            assert_eq!(unchanged.for_votes, after_last.for_votes);
            assert_eq!(unchanged.against_votes, after_last.against_votes);
            assert!(!client.has_voted(&proposal_id, &accounts.user3));
        }
    }

    /// Terminal lifecycle states reject execution, voting, and cancellation
    /// without mutating the stored proposal.
    #[test]
    fn terminal_states_reject_mutation_and_reexecution() {
        let (env, client, accounts, proposal_id, target_id) = setup!();
        let target = MockTargetClient::new(&env, &target_id);

        // Executed.
        client.vote(&proposal_id, &accounts.user2, &true);
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&proposal_id);
        client.execute(&proposal_id);
        let executed = client.get_proposal(&proposal_id);
        assert_eq!(executed.state, ProposalState::Executed);
        assert_rejections_leave_proposal_untouched(&client, &accounts, &executed);
        assert_eq!(target.count(), 1);

        // Defeated.
        let defeated_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.vote(&defeated_id, &accounts.user2, &false);
        env.ledger()
            .set_timestamp(env.ledger().timestamp() + DURATION + 1);
        client.execute(&defeated_id);
        let defeated = client.get_proposal(&defeated_id);
        assert_eq!(defeated.state, ProposalState::Defeated);
        assert_rejections_leave_proposal_untouched(&client, &accounts, &defeated);
        assert_eq!(target.count(), 1);

        // Cancelled.
        let cancelled_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.cancel_proposal(&cancelled_id, &accounts.user1);
        let cancelled = client.get_proposal(&cancelled_id);
        assert_eq!(cancelled.state, ProposalState::Cancelled);
        assert_rejections_leave_proposal_untouched(&client, &accounts, &cancelled);
        assert_eq!(target.count(), 1);
    }

    /// Shared assertion: every state-changing entrypoint rejects a terminal
    /// proposal, and the stored record is byte-for-byte unchanged.
    fn assert_rejections_leave_proposal_untouched(
        client: &SorobanForgeDaoGovernanceClient<'_>,
        accounts: &TestAccounts,
        before: &Proposal,
    ) {
        assert_eq!(
            client
                .try_execute(&before.proposal_id)
                .unwrap_err()
                .unwrap(),
            ForgeError::InvalidInput
        );
        assert_eq!(
            client
                .try_vote(&before.proposal_id, &accounts.user2, &true)
                .unwrap_err()
                .unwrap(),
            ForgeError::InvalidInput
        );
        assert_eq!(
            client
                .try_cancel_proposal(&before.proposal_id, &before.proposer)
                .unwrap_err()
                .unwrap(),
            ForgeError::InvalidInput
        );
        assert_eq!(&client.get_proposal(&before.proposal_id), before);
    }

    /// A reverted dispatch is retryable: the proposal stays `Succeeded` and
    /// the same proposal can complete once the target stops reverting.
    #[test]
    fn retryable_dispatch_failure_keeps_proposal_succeeded_until_success() {
        let (env, _token, _tc, _contract_id, client, accounts) = bonded_env!();
        let target_id = env.register(MockTarget, ());
        let target = MockTargetClient::new(&env, &target_id);
        target.set_revert(&true);

        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.vote(&proposal_id, &accounts.user2, &true);
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&proposal_id);

        let before_failure = client.get_proposal(&proposal_id);
        assert_eq!(before_failure.state, ProposalState::Succeeded);

        assert_eq!(
            client.try_execute(&proposal_id).unwrap_err().unwrap(),
            ForgeError::ContractInvocationFailed
        );
        assert_eq!(&client.get_proposal(&proposal_id), &before_failure);
        assert_eq!(target.count(), 0);

        target.set_revert(&false);
        client.execute(&proposal_id);
        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Executed
        );
        assert_eq!(target.count(), 1);
    }

    #[test]
    fn vote_power_snapshot_queries_cover_before_after_and_finalized_proposals() {
        let (env, _token, tc, _contract_id, client, accounts, target_id) = fresh_bond!();
        env.ledger().set_sequence_number(42);
        env.ledger().set_timestamp(START);

        // Unknown proposal returns NotFound across all snapshot queries.
        assert_eq!(
            client.try_get_proposal_snapshot(&999).unwrap_err().unwrap(),
            ForgeError::NotFound
        );
        assert_eq!(
            client
                .try_get_vote_snapshot(&999, &accounts.user2)
                .unwrap_err()
                .unwrap(),
            ForgeError::NotFound
        );
        assert_eq!(
            client
                .try_get_voter_weight(&999, &accounts.user2)
                .unwrap_err()
                .unwrap(),
            ForgeError::NotFound
        );

        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );

        // Proposal snapshot captures creation ledger sequence and timestamp.
        let prop_snap = client.get_proposal_snapshot(&proposal_id);
        assert_eq!(
            prop_snap,
            ProposalSnapshot {
                proposal_id,
                snapshot_ledger: 42,
                snapshot_timestamp: START,
            }
        );

        // Before vote: voter and non-voter queries return weight 0 and proposal snapshot ledger/time.
        assert_eq!(client.get_voter_weight(&proposal_id, &accounts.user2), 0);
        assert_eq!(
            client.get_vote_snapshot(&proposal_id, &accounts.user2),
            VoteSnapshot {
                proposal_id,
                has_voted: false,
                support: None,
                weight: 0,
                snapshot_ledger: 42,
                snapshot_timestamp: START,
            }
        );

        // Advance ledger and cast votes.
        env.ledger().set_sequence_number(55);
        env.ledger().set_timestamp(START + 100);
        client.vote(&proposal_id, &accounts.user2, &true);

        env.ledger().set_sequence_number(60);
        env.ledger().set_timestamp(START + 250);
        client.vote(&proposal_id, &accounts.user3, &false);

        // After vote: recorded weight and vote ledger/time are exposed.
        assert_eq!(
            client.get_voter_weight(&proposal_id, &accounts.user2),
            FUNDS
        );
        assert_eq!(
            client.get_vote_snapshot(&proposal_id, &accounts.user2),
            VoteSnapshot {
                proposal_id,
                has_voted: true,
                support: Some(true),
                weight: FUNDS,
                snapshot_ledger: 55,
                snapshot_timestamp: START + 100,
            }
        );

        // Later token movement does not alter recorded weight or non-voter weight.
        tc.transfer(&accounts.user2, &accounts.validator, &(FUNDS / 2));
        tc.transfer(&accounts.user3, &accounts.validator, &FUNDS);
        assert_eq!(
            client.get_voter_weight(&proposal_id, &accounts.user2),
            FUNDS
        );
        assert_eq!(
            client.get_voter_weight(&proposal_id, &accounts.user3),
            FUNDS
        );
        assert_eq!(
            client.get_voter_weight(&proposal_id, &accounts.validator),
            0
        );

        // Finalize (Defeated on tie) and verify snapshots remain immutable.
        env.ledger().set_sequence_number(100);
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&proposal_id);
        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Defeated
        );
        assert_eq!(
            client.get_vote_snapshot(&proposal_id, &accounts.user2),
            VoteSnapshot {
                proposal_id,
                has_voted: true,
                support: Some(true),
                weight: FUNDS,
                snapshot_ledger: 55,
                snapshot_timestamp: START + 100,
            }
        );
        assert_eq!(
            client.get_vote_snapshot(&proposal_id, &accounts.validator),
            VoteSnapshot {
                proposal_id,
                has_voted: false,
                support: None,
                weight: 0,
                snapshot_ledger: 42,
                snapshot_timestamp: START,
            }
        );
    }
    #[test]
    fn get_proposals_batch_preserves_order_handles_missing_and_duplicates_and_enforces_limit() {
        let (env, _token, _tc, _contract_id, client, accounts, target_id) = fresh_bond!();
        env.mock_all_auths();

        let p1 = client.propose(
            &accounts.user1,
            &target_id,
            &soroban_sdk::Bytes::from_slice(&env, b"first"),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        let p2 = client.propose(
            &accounts.user2,
            &target_id,
            &soroban_sdk::Bytes::from_slice(&env, b"second"),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );

        let mut query = soroban_sdk::Vec::new(&env);
        query.push_back(999_u64);
        query.push_back(p2);
        query.push_back(p1);
        query.push_back(p2);
        query.push_back(888_u64);

        let batch = client.get_proposals_batch(&query);
        assert_eq!(batch.len(), 5);
        assert_eq!(batch.get(0).unwrap(), ProposalLookupResult::Missing(999));
        assert_eq!(
            batch.get(1).unwrap(),
            ProposalLookupResult::Found(client.get_proposal(&p2))
        );
        assert_eq!(
            batch.get(2).unwrap(),
            ProposalLookupResult::Found(client.get_proposal(&p1))
        );
        assert_eq!(
            batch.get(3).unwrap(),
            ProposalLookupResult::Found(client.get_proposal(&p2))
        );
        assert_eq!(batch.get(4).unwrap(), ProposalLookupResult::Missing(888));

        let mut oversized = soroban_sdk::Vec::new(&env);
        for id in 0..=(MAX_BATCH_PROPOSAL_LOOKUP as u64) {
            oversized.push_back(id);
        }
        assert_eq!(
            client.try_get_proposals_batch(&oversized),
            Err(Ok(ForgeError::InvalidInput))
        );
    }
    #[test]
    fn guardian_set_clear_and_veto_succeeded_proposal() {
        let (env, _token, tc, contract_id, client, accounts, target_id) = fresh_bond!();
        env.mock_all_auths();

        let guardian = Address::generate(&env);
        assert_eq!(client.get_guardian(), None);

        client.set_guardian(&Some(guardian.clone()));
        assert_eq!(client.get_guardian(), Some(guardian.clone()));

        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &soroban_sdk::Bytes::from_slice(&env, b"action"),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.vote(&proposal_id, &accounts.user1, &true);
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&proposal_id); // Active -> Succeeded
        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Succeeded
        );

        client.veto_proposal(&proposal_id);
        let veto_events_len = env.events().all().events().len();
        assert!(veto_events_len >= 2);

        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Vetoed
        );
        assert_eq!(
            client.get_proposal(&proposal_id).bond_state,
            BondState::Forfeited
        );
        assert_eq!(tc.balance(&accounts.deployer), BOND);
        assert_eq!(crate::vote_fixtures::bond_custody(&tc, &contract_id), 0);
        assert_eq!(bond_held(&env, &contract_id), 0);

        // Vetoed proposal cannot be executed or vetoed again.
        assert_eq!(
            client.try_execute(&proposal_id),
            Err(Ok(ForgeError::InvalidInput))
        );
        assert_eq!(
            client.try_veto_proposal(&proposal_id),
            Err(Ok(ForgeError::InvalidInput))
        );

        // Clearing guardian removes guardian role.
        client.set_guardian(&None);
        assert_eq!(client.get_guardian(), None);
        assert_eq!(
            client.try_veto_proposal(&proposal_id),
            Err(Ok(ForgeError::Unauthorized))
        );
    }

    #[test]
    fn veto_rejects_non_guardian_and_non_succeeded_states() {
        let (env, _token, _tc, _contract_id, client, accounts, target_id) = fresh_bond!();
        env.mock_all_auths();

        let guardian = Address::generate(&env);
        client.set_guardian(&Some(guardian));

        // Active proposal cannot be vetoed.
        let active_id = client.propose(
            &accounts.user1,
            &target_id,
            &soroban_sdk::Bytes::from_slice(&env, b"active"),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        assert_eq!(
            client.try_veto_proposal(&active_id),
            Err(Ok(ForgeError::InvalidInput))
        );

        // Executed proposal cannot be vetoed.
        let exec_id = client.propose(
            &accounts.user2,
            &target_id,
            &soroban_sdk::Bytes::from_slice(&env, b"exec"),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.vote(&exec_id, &accounts.user2, &true);
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&exec_id); // Active -> Succeeded
        client.execute(&exec_id); // Succeeded -> Executed
        assert_eq!(client.get_proposal(&exec_id).state, ProposalState::Executed);
        assert_eq!(
            client.try_veto_proposal(&exec_id),
            Err(Ok(ForgeError::InvalidInput))
        );

        // Unauthenticated veto call is rejected when auths are not mocked.
        let env_strict = Env::default();
        env_strict.mock_all_auths(); // the constructor needs the admin's signature
        let id_strict = env_strict.register(DaoGovernance, (&Address::generate(&env_strict),));
        env_strict.set_auths(&[]);
        let client_strict = DaoGovernanceClient::new(&env_strict, &id_strict);
        let token_strict = Address::generate(&env_strict);
        client_strict.initialize(&token_strict);
        assert!(client_strict.try_veto_proposal(&1).is_err());
    }

    #[test]
    fn veto_emits_events_and_rejects_non_guardian_auth() {
        use soroban_sdk::testutils::{MockAuth, MockAuthInvoke};
        use soroban_sdk::IntoVal;

        let (env, _token, tc, contract_id, client, accounts, target_id) = fresh_bond!();
        let guardian = Address::generate(&env);
        let impostor = Address::generate(&env);

        env.mock_all_auths();
        client.set_guardian(&Some(guardian.clone()));

        let proposal_id = client.propose(
            &accounts.user1,
            &target_id,
            &Bytes::from_slice(&env, b"veto-me"),
            &DURATION,
            &soroban_sdk::Vec::new(&env),
            &None,
        );
        client.vote(&proposal_id, &accounts.user1, &true);
        env.ledger().set_timestamp(START + DURATION + 1);
        client.execute(&proposal_id); // Active -> Succeeded

        // Non-guardian / impostor auth is rejected on veto_proposal.
        env.mock_auths(&[MockAuth {
            address: &impostor,
            invoke: &MockAuthInvoke {
                contract: &contract_id,
                fn_name: "veto_proposal",
                args: (proposal_id,).into_val(&env),
                sub_invokes: &[],
            },
        }]);
        assert!(client.try_veto_proposal(&proposal_id).is_err());
        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Succeeded
        );

        // Guardian vetoes succeeded proposal with explicit auth and forfeits bond.
        env.mock_auths(&[MockAuth {
            address: &guardian,
            invoke: &MockAuthInvoke {
                contract: &contract_id,
                fn_name: "veto_proposal",
                args: (proposal_id,).into_val(&env),
                sub_invokes: &[],
            },
        }]);
        client.veto_proposal(&proposal_id);
        assert!(env.events().all().events().len() >= 2);

        assert_eq!(
            client.get_proposal(&proposal_id).state,
            ProposalState::Vetoed
        );
        assert_eq!(
            client.get_proposal(&proposal_id).bond_state,
            BondState::Forfeited
        );
        assert_eq!(tc.balance(&accounts.deployer), BOND);
    }

    #[test]
    fn supermajority_threshold_bounds_and_policy_isolation() {
        let (_env, _token, _token_client, _contract_id, client, _accounts, _target_id) =
            fresh_bond!();

        assert_eq!(client.get_supermajority_threshold(), None);

        assert_eq!(
            client
                .try_set_supermajority_threshold(&Some(4_999))
                .unwrap_err()
                .unwrap(),
            ForgeError::InvalidInput
        );
        assert_eq!(
            client
                .try_set_supermajority_threshold(&Some(10_001))
                .unwrap_err()
                .unwrap(),
            ForgeError::InvalidInput
        );

        let before_policy = client.get_governance_policy();
        client.set_supermajority_threshold(&Some(6_000));
        assert_eq!(client.get_supermajority_threshold(), Some(6_000));
        assert_eq!(client.get_governance_policy(), before_policy);

        client.set_supermajority_threshold(&None);
        assert_eq!(client.get_supermajority_threshold(), None);
        assert_eq!(client.get_governance_policy(), before_policy);
    }

    #[test]
    fn supermajority_threshold_rejects_ties_and_never_changes_open_votes() {
        let (env, token, _token_client, _contract_id, client, accounts, target_id) = fresh_bond!();
        let token_sac = soroban_sdk::token::StellarAssetClient::new(&env, &token);
        let propose = || {
            client.propose(
                &accounts.user1,
                &target_id,
                &payload(&env),
                &DURATION,
                &soroban_sdk::Vec::new(&env),
                &None,
            )
        };
        // Voters need a checkpoint taken before the proposals exist.
        let prep = |weight: i128| {
            let voter = Address::generate(&env);
            token_sac.mint(&voter, &weight);
            crate::vote_fixtures::lock_votes(&client, &voter);
            voter
        };
        let (v51, v49, v50a, v50b) = (prep(51), prep(49), prep(50), prep(50));
        env.ledger().with_mut(|l| l.sequence_number += 1);

        // Opened with no threshold: stays on a simple majority.
        let before = propose();
        client.set_supermajority_threshold(&Some(5_000));
        let tied = propose();
        client.set_supermajority_threshold(&Some(9_000));
        client.vote(&before, &v51, &true);
        client.vote(&before, &v49, &false);
        client.vote(&tied, &v50a, &true);
        client.vote(&tied, &v50b, &false);

        env.ledger().set_timestamp(START + DURATION);
        client.execute(&before);
        client.execute(&tied);
        assert_eq!(client.get_proposal(&before).state, ProposalState::Succeeded);
        assert_eq!(client.get_proposal(&tied).state, ProposalState::Defeated);
    }

    #[test]
    fn supermajority_threshold_exact_and_just_below_and_default() {
        let (env, token, _token_client, _contract_id, client, accounts, target_id) = fresh_bond!();
        let deps = soroban_sdk::Vec::new(&env);
        let token_sac = soroban_sdk::token::StellarAssetClient::new(&env, &token);

        // Default (None): simple strict majority (> 50%) passes
        let v_def_for = soroban_sdk::Address::generate(&env);
        let v_def_against = soroban_sdk::Address::generate(&env);
        token_sac.mint(&v_def_for, &501);
        token_sac.mint(&v_def_against, &499);
        crate::vote_fixtures::lock_votes(&client, &v_def_for);
        crate::vote_fixtures::lock_votes(&client, &v_def_against);
        env.ledger().with_mut(|l| l.sequence_number += 1);

        let p_default = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &deps,
            &None,
        );
        client.vote(&p_default, &v_def_for, &true);
        client.vote(&p_default, &v_def_against, &false);

        env.ledger()
            .set_timestamp(env.ledger().timestamp() + DURATION + 1);
        client.execute(&p_default);
        assert_eq!(
            client.get_proposal(&p_default).state,
            ProposalState::Succeeded
        );

        client.set_supermajority_threshold(&Some(6_000));
        assert_eq!(client.get_supermajority_threshold(), Some(6_000));

        // Exactly at 60.00% (600 for vs 400 against -> 600/1000 = 60%)
        let v_for = soroban_sdk::Address::generate(&env);
        let v_against = soroban_sdk::Address::generate(&env);
        token_sac.mint(&v_for, &600);
        token_sac.mint(&v_against, &400);
        crate::vote_fixtures::lock_votes(&client, &v_for);
        crate::vote_fixtures::lock_votes(&client, &v_against);
        env.ledger().with_mut(|l| l.sequence_number += 1);
        let p_exact = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &deps,
            &None,
        );
        client.vote(&p_exact, &v_for, &true);
        client.vote(&p_exact, &v_against, &false);

        let prop_exact_before = client.get_proposal(&p_exact);
        assert_eq!(prop_exact_before.for_votes, 600);
        assert_eq!(prop_exact_before.against_votes, 400);

        env.ledger()
            .set_timestamp(env.ledger().timestamp() + DURATION + 1);
        client.execute(&p_exact);
        assert_eq!(
            client.get_proposal(&p_exact).state,
            ProposalState::Succeeded
        );

        // Just below 60.00% (599 for vs 401 against -> 59.9% < 60.0%)
        let v_for_low = soroban_sdk::Address::generate(&env);
        let v_against_high = soroban_sdk::Address::generate(&env);
        token_sac.mint(&v_for_low, &599);
        token_sac.mint(&v_against_high, &401);
        crate::vote_fixtures::lock_votes(&client, &v_for_low);
        crate::vote_fixtures::lock_votes(&client, &v_against_high);
        env.ledger().with_mut(|l| l.sequence_number += 1);
        let p_below = client.propose(
            &accounts.user1,
            &target_id,
            &payload(&env),
            &DURATION,
            &deps,
            &None,
        );
        client.vote(&p_below, &v_for_low, &true);
        client.vote(&p_below, &v_against_high, &false);

        env.ledger()
            .set_timestamp(env.ledger().timestamp() + DURATION + 1);
        client.execute(&p_below);
        assert_eq!(client.get_proposal(&p_below).state, ProposalState::Defeated);
    }
}

// Negative authorization coverage for the bond-bearing entrypoints
// (`propose`, `cancel_proposal`, `execute`), following the escrow suite's
// two-layer pattern (issue #62's scope, extended to the new entrypoints).
#[cfg(test)]
mod authz;

// Randomized property suite covering the vote-tally, deadline/lifecycle,
// and finalization-outcome invariants (issue #62).
#[cfg(test)]
mod props;

// Dedicated test suite for the revise_vote entrypoint (issue #704).
#[cfg(test)]
mod vote_revision_tests;

#[cfg(test)]
mod indexer_fixtures;

#[cfg(test)]
mod model_check;

#[cfg(test)]
mod vote_transfer_props;

#[cfg(test)]
mod snapshot_tests;

/// Shared helpers for tests that need voting weight.
#[cfg(test)]
mod vote_fixtures {
    use super::*;
    use soroban_sdk::token::{StellarAssetClient, TokenClient};

    /// Lock as many governance tokens for `account` as its wallet holds,
    /// minting the locked part so wallet assertions keep their values.
    /// Needs mocked authorization.
    pub fn lock_votes(client: &SorobanForgeDaoGovernanceClient, account: &Address) {
        let env = &client.env;
        let token = env.as_contract(&client.address, || {
            DaoGovernance::governance_token_impl(env).unwrap()
        });
        let missing = TokenClient::new(env, &token).balance(account) - client.get_deposit(account);
        StellarAssetClient::new(env, &token).mint(account, &missing);
        client.deposit_votes(account, &missing);
    }

    /// The contract's `token` balance excluding locked votes: what bonds hold.
    pub fn bond_custody(token: &TokenClient, contract: &Address) -> i128 {
        let env = &token.env;
        let (governance_token, total) = env.as_contract(contract, || {
            (
                DaoGovernance::governance_token_impl(env).ok(),
                DaoGovernance::total_deposits_impl(env),
            )
        });
        let locked = if governance_token == Some(token.address.clone()) {
            total
        } else {
            0
        };
        token.balance(contract) - locked
    }
}
