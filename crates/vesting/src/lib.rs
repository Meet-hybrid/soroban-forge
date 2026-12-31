#![no_std]

//! # Soroban Forge — Vesting contract
//!
//! A token-vesting contract that releases a beneficiary's tokens over time.
//! Two schedule shapes share one id space and one claim path:
//!
//! - **linear** ([`VestingSchedule`], created by `create_schedule`) — an
//!   optional cliff followed by a straight-line ramp to `duration`;
//! - **tranche** ([`TrancheSchedule`], created by `create_tranche_schedule`) —
//!   an explicit, ordered table of discrete unlocks.
//!
//! The two are deliberately **not** merged into one record: the linear
//! record's wire shape and its floor-division math stay exactly as they were,
//! and a tranche schedule lives under its own `DataKey` variant.
//!
//! Timings in both shapes are expressed as **durations in seconds measured
//! from the schedule start** (the ledger timestamp recorded at creation).
//!
//! ## Linear shape
//!
//! ```text
//! start ......... start+cliff ................... start+duration
//!   |             (claims become possible)        (fully vested)
//!   |  Locked    |            Vesting (linear)  |
//! ```
//!
//! The vested amount at ledger time `t` is:
//! - `0` when `t < start + cliff`,
//! - `total_amount` when `t >= start + duration`,
//! - otherwise `total_amount * (t - (start + cliff)) / (duration - cliff)`,
//!   using integer (floor) division so claims never round up.
//!
//! ## Tranche shape
//!
//! A grant agreement of the form "25% at TGE, 25% at +6 months, 50% at +12
//! months" is not expressible as a ramp, so the tranche kind takes the unlock
//! table verbatim: an ordered list of [`Tranche`]s, each an offset from
//! `start` plus the amount that unlocks at it.
//!
//! ```text
//!        t1            t2                t3
//! start   |             |                 |
//!   |     |   tranche 1  |   tranche 2     |   tranche 3
//!   | Locked  (a1)         (a2)              (a3)
//!   |     |  vested:      vested:           vested:
//!   |     |     0  ->     a1  ->            a1+a2  ->  total
//!   +-----+--------------+------------------+---------.
//! ```
//!
//! Offsets are strictly increasing, so the vested amount is a **step function**
//! of the sum of every tranche whose offset has elapsed: `0` before `t1`,
//! `a1` between `t1` and `t2`, `a1 + a2` between `t2` and `t3`, and the full
//! total from `t3` on. Nothing accrues between unlocks, and the vested amount
//! never decreases, so a claim at any moment pays exactly the difference
//! since the last one.
//!
//! Unlock progress is compared on the *elapsed offset* rather than on
//! `start + unlock_at`, so an offset of `u64::MAX` cannot overflow: that
//! tranche simply never unlocks.
//!
//! ## Cliffed-tranche shape
//!
//! A third additive kind, [`TrancheVestingSchedule`] created by
//! `create_tranche_vesting_schedule`, holds a table of [`VestingTranche`]s.
//! Each entry carries its own `amount`, `cliff`, and `duration` measured from
//! the shared `start` and vests linearly from its cliff to its duration,
//! independently of every other entry. `claimable` and `claim` aggregate all
//! tranches; `claim_tranche` and `claimable_tranche` address one tranche by
//! zero-based index and leave the rest untouched. Per-tranche floor residues
//! stay claimable until each tranche's final claim pays its exact remainder.
//!
//! ## Status
//!
//! Both kinds derive status from the same two inputs — ledger time and the
//! claimed amount: `Locked` before the first unlock, `Vesting` from the first
//! unlock until the final amount is claimed, `Completed` once `claimed ==
//! total_amount`. `Revoked` is reachable through `revoke` (linear) or
//! `revoke_tranche_schedule` (tranche), which freeze the schedule (see
//! *Revocation* and *Tranche revocation* below).
//!
//! Authorization model:
//! - `create_schedule` and `create_tranche_schedule` require both the
//!   beneficiary and the funder, and pull the schedule's total from the
//!   funder into the contract before anything is recorded. Every schedule is
//!   therefore backed by tokens its own funder paid in: a schedule can never
//!   be claimed out of tokens deposited for another one.
//! - `revoke`, `refund_revoked`, and `revoke_tranche_schedule` require the
//!   funder recorded at creation.
//! - `reassign_beneficiary` requires the funder recorded at creation.
//! - `claim` requires the current beneficiary; `claim_for` requires the
//!   explicitly named beneficiary and can pay frozen balances from prior
//!   assignments.
//!
//! ## Revocation
//!
//! `revoke(schedule_id)` terminates a linear schedule before completion:
//! `Locked | Vesting -> Revoked`, permanently stopping further vesting.
//! Only the **funder** recorded at creation may revoke (`require_auth` on
//! it); the beneficiary cannot. The vested amount at the revocation ledger
//! timestamp is frozen into the record (`revoked_vested`): `claim` after
//! revocation succeeds only up to that amount — everything already vested
//! stays claimable — and `claimable` returns `0` once it is claimed.
//! Nothing after the revocation timestamp ever vests.
//!
//! ## Beneficiary reassignment
//!
//! `reassign_beneficiary` is funder-only and applies to linear schedules.
//! At the reassignment timestamp it snapshots the amount vested under the
//! unchanged cliff-and-duration formula. The outgoing beneficiary keeps their
//! vested-but-unclaimed amount; the incoming beneficiary accrues only the
//! increase after that snapshot. Historical balances are stored by schedule
//! id and beneficiary, so `claim_for`/`claimable_for` address former
//! beneficiaries without mixing grants. Reassignment is counted but
//! unlimited, and cannot alter total amount, start, cliff, or duration. A
//! reassignment at the same ledger timestamp gives the new beneficiary zero
//! accrual at that boundary. Revoked schedules reject reassignment; if a
//! reassigned schedule is later revoked, prior frozen balances remain intact
//! and the current beneficiary is capped by `revoked_vested`.
//!
//! Revoking a `Completed` or already-`Revoked` schedule is rejected with
//! [`ForgeError::InvalidInput`], so double-revoke is impossible; a caller
//! other than the funder is rejected by host authorization.
//!
//! Revocation of a linear schedule is pure state-machine logic: it writes the
//! frozen amount and the status and moves no tokens. The frozen remainder is
//! settled through the same SEP-41 transfer path as any other claim (issue
//! #50), and the unvested remainder is returned through `refund_revoked`.
//! Revocation itself adds no storage tier (issue #55).
//!
//! ## Tranche revocation
//!
//! `revoke_tranche_schedule(schedule_id)` terminates a tranche schedule before
//! all tranches have unlocked: `Locked | Vesting -> Revoked`, permanently
//! stopping further unlocks. Only the **funder** recorded at creation may
//! revoke (`require_auth` on it); the beneficiary cannot.
//!
//! At revocation, the cumulative amount unlocked at the current ledger
//! timestamp is frozen in `revoked_unlocked`, and the locked remainder
//! (`total_amount - revoked_unlocked`) is **refunded atomically to the funder
//! in the same call** and recorded in `refunded_amount`. The SEP-41 transfer
//! runs **before** the schedule write (transfer-before-state), so a failed
//! transfer returns [`ForgeError::TokenTransferFailed`] with the schedule left
//! unchanged.
//!
//! Tranches unlocked at or before the revocation timestamp stay claimable by
//! the beneficiary via `claim` / `claim_for`. `claimable` after revocation
//! returns `revoked_unlocked - claimed` (`0` once drained). Attempting to
//! `claim` or `claim_for` locked tranches after revocation (once no unlocked
//! balance remains) is rejected with [`ForgeError::InvalidInput`].
//!
//! Double-revoke, revoking a `Completed` schedule, and revoking once every
//! tranche has already unlocked (`unlocked_at_revocation >= total_amount`) are
//! all rejected with [`ForgeError::InvalidInput`]. `get_tranche_schedule`
//! reports `status == VestingStatus::Revoked`, `revoked_unlocked`, and
//! `refunded_amount`; `get_status` reports `VestingStatus::Revoked`.
//!
//! ## Revoked refund
//!
//! The unvested remainder of a revoked linear schedule —
//! `total_amount - revoked_vested` — is returned to the funder by
//! `refund_revoked`, which requires the funder recorded at creation. The
//! amount already refunded is tracked under its own
//! `DataKey::RevokedRefund(u64)` key rather than a new `VestingSchedule`
//! field, so stored schedule records keep their exact shape. The refund
//! transfers before that key is written, and once the remainder has been
//! returned a repeat call returns `0` without issuing a transfer. A schedule
//! revoked after it had fully vested has nothing to refund and returns `0`.
//!
//! ## Storage and TTL maintenance
//!
//! Schedule-scoped records — `Schedule(id)`, `TrancheSchedule(id)`,
//! `FormerBeneficiaryClaim(id, beneficiary)`, `RevokedRefund(id)`, and
//! `PendingBeneficiary(id)` — live in **persistent** storage, each under its
//! own key and TTL. `Count` and `LegacyIndexEnd` remain the only instance
//! entries; the beneficiary/funder enumeration indexes are already persistent.
//! Every write bumps its entry's TTL with the shared 30-day threshold/extend
//! policy. `touch_ttl(schedule_id)` is a permissionless keeper entrypoint
//! that extends those per-id entries without changing business state and
//! returns [`ForgeError::NotFound`] for an unknown or expired id.
//!
//! ## Upgrade compatibility
//!
//! Adding the funder, revocation, and reassignment fields to the stored linear record is a
//! **storage-breaking upgrade**, following the pattern documented in
//! `docs/contracts/vesting.md`:
//!
//! - `VestingSchedule` contains `funder: Address`, `revoked_vested:
//!   Option<i128>`, `reassignment_vested: i128`, `beneficiary_claimed: i128`,
//!   and `reassignment_count: u32`. Under
//!   Soroban's `#[contracttype]` encoding every struct field is a required
//!   key, so records written by an earlier build do **not**
//!   deserialize into the new type: a deployed contract must migrate or
//!   reset its records when upgrading. The `FormerBeneficiaryClaim` key
//!   stores frozen historical balances.
//! - `TrancheSchedule` similarly adds `funder: Address`,
//!   `revoked_unlocked: Option<i128>`, and `refunded_amount: i128` to support
//!   tranche revocation; existing tranche records likewise require migration
//!   or storage reset on upgrade.
//! - Moving schedule records from instance to persistent storage keeps the
//!   existing `DataKey` variants, so the instance-to-persistent migration is
//!   lazy and non-breaking: reads check persistent first and fall back to the
//!   instance key left by an older build; the next write (including
//!   `touch_ttl`) moves the record to persistent storage and removes the
//!   legacy instance copy. A persistent entry that has already expired is
//!   `NotFound` until the ledger entry is restored (`RestoreFootprint`) —
//!   contract calls never silently recreate a default record.
//! - `claimable`, `claimable_for`, `get_status`, `get_schedule`, and
//!   `get_tranche_schedule` are read-only views.
//!
//! ## Settlement (load-bearing)
//!
//! The contract custodies the configured SEP-41 token and `claim` settles
//! through it: the newly claimable amount is transferred from this contract
//! to the beneficiary, and the schedule is written only after that transfer
//! succeeds. The transfer-before-state ordering mirrors
//! `crates/escrow/src/lib.rs` — a failed transfer (empty contract balance,
//! undeployed token) returns [`ForgeError::TokenTransferFailed`] with
//! `claimed` and `status` untouched. A zero-claim call exits before the
//! transfer, so no empty transfers are ever issued. Soroban's frame rollback
//! is the outer atomicity guarantee: any `Err` returned from `claim` reverts
//! the whole invocation, including sub-invocations.

#[cfg(test)]
extern crate std;

use soroban_forge_shared_utils::{transfer_to_contract, ForgeError};
use soroban_sdk::{contract, contractclient, contractimpl, contracttype, token, Address, Env, Vec};

mod types;
pub use types::{TrancheVestingSchedule, VestingTranche};

/// Maximum number of tranches a single schedule may carry.
///
/// Grant agreements express unlock tables with a handful of entries (a TGE
/// tranche plus quarterly or half-yearly ones), and every claimable/status
/// call scans the stored table, so the cap bounds the instruction use of a
/// claim. Creation rejects a longer table with [`ForgeError::InvalidInput`]
/// rather than truncating it. The cap is deliberately generous relative to
/// real agreements; raise it only with a reason.
pub const MAX_TRANCHES: u32 = 32;

/// Maximum duration (in seconds) allowed for a linear vesting schedule
/// (10 years = 315,360,000 seconds).
///
/// Creation rejects a linear schedule with `duration == 0`,
/// `duration > MAX_VESTING_DURATION`, or `cliff > duration` with
/// [`ForgeError::InvalidInput`].
pub const MAX_VESTING_DURATION: u64 = 10 * 365 * 24 * 60 * 60;

/// Alias for [`MAX_VESTING_DURATION`] for callers referencing schedule bounds.
pub const MAX_SCHEDULE_DURATION: u64 = MAX_VESTING_DURATION;

/// Public interface for the Soroban Forge vesting contract.
///
/// Declared as a `contractclient` trait so SDK consumers (and the TypeScript
/// SDK generator) get a strongly-typed client without coupling to the
/// implementation crate.
mod migrations;

#[contractclient(name = "SorobanForgeVestingClient")]
pub trait SorobanForgeVesting {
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

    /// Create a new vesting schedule for `beneficiary`.
    ///
    /// `cliff` and `duration` are seconds measured from creation
    /// (`cliff <= duration`, `duration > 0`, `total_amount > 0`, and
    /// `funder != beneficiary`). Returns the stable schedule id. The
    /// beneficiary and the funder are both authorized at creation time, and
    /// `total_amount` is transferred from the funder into the contract before
    /// the schedule is recorded. The funder is the only party that may
    /// later [`revoke`](Self::revoke) or
    /// [`reassign_beneficiary`](Self::reassign_beneficiary) it.
    fn create_schedule(
        env: Env,
        funder: Address,
        beneficiary: Address,
        token: Address,
        total_amount: i128,
        cliff: u64,
        duration: u64,
    ) -> Result<u64, soroban_forge_shared_utils::ForgeError>;

    /// Create multiple linear vesting schedules in one atomic call.
    ///
    /// `schedules` is a batch of [`CreateScheduleArgs`]; every entry must
    /// specify the same token contract. The funder authorizes the batch and
    /// funds the aggregate token amount in a single SEP-41 transfer before any
    /// schedule record is written, so a failed transfer rolls the whole batch
    /// back.
    ///
    /// Batches are limited to at most 10 schedules. Each schedule is validated
    /// individually (`total_amount > 0`, `duration > 0`, `cliff <= duration`),
    /// and any invalid entry rejects the entire batch.
    ///
    /// Sequential ids are allocated from the shared counter, and each creation
    /// emits a [`ScheduleCreated`] event.
    ///
    /// # Errors
    ///
    /// * [`ForgeError::InvalidInput`] — the batch is empty or longer than 10,
    ///   the entries specify different tokens, or any entry has
    ///   `total_amount <= 0`, `duration == 0`, `cliff > duration`, or a
    ///   beneficiary equal to the funder.
    /// * [`ForgeError::ArithmeticOverflow`] — the aggregate token amount across
    ///   all schedules would overflow `i128`.
    /// * [`ForgeError::TokenTransferFailed`] — the aggregate transfer from the
    ///   funder to the contract failed.
    fn create_schedules_batch(
        env: Env,
        funder: Address,
        schedules: Vec<CreateScheduleArgs>,
    ) -> Result<Vec<u64>, ForgeError>;

    /// Create a new tranche (discrete unlock) vesting schedule for
    /// `beneficiary`.
    ///
    /// `funder` is the party that funds the grant: it authorizes the call,
    /// the table's total is transferred from it into the contract before the
    /// schedule is recorded (mirroring `create_schedule`), and it is the only
    /// address that may later call
    /// [`revoke_tranche_schedule`](Self::revoke_tranche_schedule).
    ///
    /// `tranches` is the unlock table: an ordered list of [`Tranche`]s, each
    /// an offset in seconds from creation plus the amount that unlocks at it.
    /// It must be non-empty, hold at most [`MAX_TRANCHES`] entries with
    /// strictly increasing offsets and positive amounts, and sum to at most
    /// `i128::MAX`. The table is validated, stored once, and immutable
    /// afterwards. The id comes from the same counter as
    /// [`create_schedule`](Self::create_schedule), so both kinds share one id
    /// space.
    ///
    /// # Errors
    ///
    /// * [`ForgeError::InvalidInput`] — the table is empty, longer than
    ///   [`MAX_TRANCHES`], holds a non-positive amount, an offset that does
    ///   not strictly increase, or `funder == beneficiary`.
    /// * [`ForgeError::ArithmeticOverflow`] — the table's amounts sum past
    ///   `i128::MAX`.
    fn create_tranche_schedule(
        env: Env,
        funder: Address,
        beneficiary: Address,
        token: Address,
        tranches: Vec<Tranche>,
    ) -> Result<u64, soroban_forge_shared_utils::ForgeError>;

    /// Create a cliffed-tranche vesting schedule with independent per-tranche
    /// cliffs and durations.
    ///
    /// Each [`VestingTranche`] carries its own `amount`, `cliff`, and
    /// `duration` measured from the creation timestamp; it vests linearly
    /// from its cliff through its duration independently of the other
    /// tranches. The table must be non-empty, hold at most [`MAX_TRANCHES`]
    /// entries, have positive amounts, `duration > 0`,
    /// `duration <= MAX_VESTING_DURATION`, `cliff <= duration`, and a total
    /// that fits in `i128`. Both `funder` (who pays the total in and signs)
    /// and `beneficiary` authorize creation; ids come from the shared counter.
    fn create_tranche_vesting_schedule(
        env: Env,
        funder: Address,
        beneficiary: Address,
        token: Address,
        tranches: Vec<VestingTranche>,
    ) -> Result<u64, soroban_forge_shared_utils::ForgeError>;

    /// Revoke a tranche schedule before all tranches have unlocked, refund
    /// the locked remainder to the funder, and permanently stop further
    /// unlocks.
    ///
    /// Transitions `Locked | Vesting -> Revoked`, freezes the cumulative
    /// unlocked amount at the revocation ledger timestamp in
    /// `revoked_unlocked`, transfers `total_amount - revoked_unlocked` (the
    /// locked remainder) from the contract to the funder in the same call,
    /// and records that refunded amount in `refunded_amount`. The refund
    /// transfer runs **before** the schedule write (transfer-before-state),
    /// so a failed transfer returns [`ForgeError::TokenTransferFailed`] with
    /// the schedule unchanged.
    ///
    /// Tranches that have already unlocked at the revocation timestamp remain
    /// claimable by the beneficiary via `claim` / `claim_for`. Once those
    /// unlocked tranches are claimed (or if none had unlocked), `claimable`
    /// returns `0` and any subsequent `claim` / `claim_for` attempting to
    /// claim locked tranches is rejected with [`ForgeError::InvalidInput`].
    ///
    /// Requires the `funder` recorded at creation; the beneficiary cannot
    /// revoke.
    ///
    /// # Errors
    ///
    /// * [`ForgeError::NotFound`] — no tranche schedule with this id (a
    ///   linear id is `NotFound` here).
    /// * [`ForgeError::InvalidInput`] — the schedule is `Completed`, already
    ///   `Revoked`, or every tranche has already unlocked (nothing left
    ///   locked to revoke).
    /// * [`ForgeError::ArithmeticOverflow`] — the locked remainder or
    ///   unlocked-vs-claimed balance fails checked arithmetic.
    /// * [`ForgeError::TokenTransferFailed`] — the token contract rejected
    ///   the refund transfer; the schedule is left unchanged.
    fn revoke_tranche_schedule(
        env: Env,
        schedule_id: u64,
    ) -> Result<i128, soroban_forge_shared_utils::ForgeError>;

    /// Revoke a linear schedule before completion and permanently stop
    /// further vesting.
    ///
    /// Transitions `Locked | Vesting -> Revoked` and freezes the vested
    /// amount at the revocation ledger timestamp: `claim` afterwards
    /// succeeds only up to that amount, and `claimable` returns `0` once it
    /// is claimed. Pure state-machine logic — no tokens move at revocation.
    /// Requires the `funder` recorded at creation; the beneficiary cannot
    /// revoke.
    ///
    /// # Errors
    ///
    /// * [`ForgeError::NotFound`] — no linear schedule with this id (a
    ///   tranche id is `NotFound` here).
    /// * [`ForgeError::InvalidInput`] — the schedule is `Completed` or
    ///   already `Revoked`; double-revoke is impossible.
    /// * [`ForgeError::Unauthorized`] — the funder authorization is missing
    ///   or invalid (a non-funder caller is rejected at the host).
    fn revoke(env: Env, schedule_id: u64) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Return the unvested remainder of a revoked linear schedule to its
    /// funder, and return the amount transferred.
    ///
    /// Refunds `total_amount - revoked_vested - already_refunded`. The SEP-41
    /// transfer runs before the refunded amount is recorded. Returns `0`
    /// without a transfer when nothing is left to refund (fully vested at
    /// revocation, or already refunded). Requires the `funder` recorded at
    /// creation.
    ///
    /// # Errors
    ///
    /// * [`ForgeError::NotFound`] — no linear schedule with this id (a
    ///   tranche id is `NotFound` here).
    /// * [`ForgeError::InvalidInput`] — the schedule is not `Revoked`.
    /// * [`ForgeError::ArithmeticOverflow`] — the refundable amount does not
    ///   fit the recorded totals.
    /// * [`ForgeError::TokenTransferFailed`] — the token contract rejected
    ///   the refund; nothing is recorded.
    fn refund_revoked(
        env: Env,
        schedule_id: u64,
    ) -> Result<i128, soroban_forge_shared_utils::ForgeError>;

    /// Reassign a linear schedule's unvested balance to a new beneficiary.
    /// Vested-but-unclaimed tokens at the reassignment timestamp stay with
    /// the old beneficiary; the new beneficiary accrues only from that point.
    /// Requires the funder recorded at creation.
    fn reassign_beneficiary(
        env: Env,
        schedule_id: u64,
        new_beneficiary: Address,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Propose reassignment of a linear schedule's unvested balance to a new beneficiary.
    ///
    /// Requires the funder recorded at creation. Stores a pending beneficiary proposal.
    /// The current beneficiary continues to accrue and claim tokens until the proposal is accepted.
    fn propose_reassignment(
        env: Env,
        schedule_id: u64,
        new_beneficiary: Address,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Read the currently proposed pending beneficiary for `schedule_id`, if any.
    fn pending_beneficiary(
        env: Env,
        schedule_id: u64,
    ) -> Result<Option<Address>, soroban_forge_shared_utils::ForgeError>;

    /// Cancel a pending reassignment proposal.
    ///
    /// Requires the funder recorded at creation. Clears the pending proposal.
    fn cancel_reassignment(
        env: Env,
        schedule_id: u64,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Accept a proposed reassignment.
    ///
    /// Only the pending beneficiary can accept. On acceptance, vested tokens up to
    /// the current timestamp remain with the former beneficiary, and future accruals
    /// move atomically to the new beneficiary.
    fn accept_reassignment(
        env: Env,
        schedule_id: u64,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// List schedule IDs in creation order for the current beneficiary.
    fn schedules_for_beneficiary(
        env: Env,
        beneficiary: Address,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<u64>, ForgeError>;

    /// List schedule IDs in creation order for the recorded funder.
    fn schedules_for_funder(
        env: Env,
        funder: Address,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<u64>, ForgeError>;

    /// Read the full linear schedule record (read-only view).
    ///
    /// The record view for the linear kind, mirroring
    /// `get_tranche_schedule` and the workspace's other record views
    /// (`get_escrow`, `get_tx`, `get_proposal`, `get_subscription`) — the
    /// record-view convention of issue #125. Returns the stored record:
    /// `claimed` reflects completed claims, while `status` is the stored
    /// lifecycle state and is refreshed on claim (between claims
    /// `get_status` derives the current one from ledger time).
    ///
    /// # Errors
    ///
    /// * [`ForgeError::NotFound`] — no linear schedule with this id (a
    ///   tranche id is `NotFound` here, and vice versa).
    fn get_schedule(
        env: Env,
        schedule_id: u64,
    ) -> Result<VestingSchedule, soroban_forge_shared_utils::ForgeError>;

    /// Read the full tranche schedule record, immutable unlock table included
    /// (read-only view).
    ///
    /// The tranche kind's record view, mirroring `get_schedule` (the linear
    /// kind's, issue #125); a linear id is `NotFound` here, and vice versa.
    fn get_tranche_schedule(
        env: Env,
        schedule_id: u64,
    ) -> Result<TrancheSchedule, soroban_forge_shared_utils::ForgeError>;

    /// Read the full cliffed-tranche schedule record (read-only view).
    ///
    /// A linear or discrete-tranche id is [`ForgeError::NotFound`] here.
    fn get_tranche_vesting_schedule(
        env: Env,
        schedule_id: u64,
    ) -> Result<TrancheVestingSchedule, soroban_forge_shared_utils::ForgeError>;

    /// Claim tokens that have vested as of the current ledger time.
    ///
    /// Requires the current beneficiary. Works for both schedule kinds and
    /// transfers that beneficiary's exact vested-but-unclaimed amount. Use
    /// `claim_for` to claim a frozen balance belonging to a former
    /// beneficiary. Returns `0` without issuing a transfer when nothing is
    /// claimable on an active or completed schedule (or a drained linear
    /// revoked schedule). On a `Revoked` tranche schedule, tranches unlocked
    /// at revocation remain claimable; once drained (or when zero tranches
    /// had unlocked), further claims against locked tranches are rejected
    /// with [`ForgeError::InvalidInput`].
    ///
    /// # Errors
    ///
    /// * [`ForgeError::NotFound`] — no schedule with this id.
    /// * [`ForgeError::InvalidInput`] — the schedule is a `Revoked` tranche
    ///   schedule with no remaining unlocked balance to claim.
    /// * [`ForgeError::TokenTransferFailed`] — the token contract rejected
    ///   the payout (insufficient contract balance, undeployed token).
    /// * [`ForgeError::ArithmeticOverflow`] — the claimed total overflowed.
    fn claim(env: Env, schedule_id: u64) -> Result<i128, soroban_forge_shared_utils::ForgeError>;

    /// Claim for an explicit beneficiary, including frozen amounts owed to a
    /// former beneficiary. The named beneficiary must authorize the claim.
    fn claim_for(
        env: Env,
        schedule_id: u64,
        beneficiary: Address,
    ) -> Result<i128, soroban_forge_shared_utils::ForgeError>;

    /// Claim only the vested amount of one tranche of a cliffed-tranche
    /// schedule. Requires the current beneficiary; other tranches are
    /// untouched. Returns `0` without transferring when nothing is claimable.
    /// An index outside the tranche table is
    /// [`ForgeError::TrancheIndexOutOfRange`].
    fn claim_tranche(
        env: Env,
        schedule_id: u64,
        tranche_index: u32,
    ) -> Result<i128, soroban_forge_shared_utils::ForgeError>;

    /// Return the amount currently claimable from one tranche of a
    /// cliffed-tranche schedule (read-only).
    fn claimable_tranche(
        env: Env,
        schedule_id: u64,
        tranche_index: u32,
    ) -> Result<i128, soroban_forge_shared_utils::ForgeError>;

    /// Return the amount currently claimable by `schedule_id` (read-only).
    ///
    /// Returns the current beneficiary's claimable balance. Kind-aware: a
    /// linear id is measured against its cliff and duration, a tranche id
    /// against its unlock table.
    fn claimable(
        env: Env,
        schedule_id: u64,
    ) -> Result<i128, soroban_forge_shared_utils::ForgeError>;

    /// Return the claimable amount for an explicit beneficiary.
    fn claimable_for(
        env: Env,
        schedule_id: u64,
        beneficiary: Address,
    ) -> Result<i128, soroban_forge_shared_utils::ForgeError>;

    /// Read the current lifecycle status of `schedule_id` (read-only).
    fn get_status(
        env: Env,
        schedule_id: u64,
    ) -> Result<VestingStatus, soroban_forge_shared_utils::ForgeError>;

    /// Preview claimable amount and unlock schedule timing (read-only view).
    ///
    /// Evaluates at current ledger time without modifying contract state.
    /// Returns the claimable amount, evaluated ledger timestamp, and the
    /// timestamp of the next unlock boundary (`None` when completed, revoked,
    /// or post-final).
    fn preview_claimable(
        env: Env,
        schedule_id: u64,
    ) -> Result<TranchePreview, soroban_forge_shared_utils::ForgeError>;

    /// Alias for [`preview_claimable`](Self::preview_claimable).
    fn preview_tranche(
        env: Env,
        schedule_id: u64,
    ) -> Result<TranchePreview, soroban_forge_shared_utils::ForgeError>;

    /// Read the derived status summary of a linear schedule, including its
    /// configured cliff duration and cliff timestamp (read-only).
    ///
    /// # Errors
    ///
    /// * [`ForgeError::NotFound`] — no linear schedule with this id.
    fn get_schedule_status(
        env: Env,
        schedule_id: u64,
    ) -> Result<ScheduleStatus, soroban_forge_shared_utils::ForgeError>;

    /// Extend the persistent TTL of a schedule and its per-id companion
    /// entries without changing business state (permissionless keeper call).
    ///
    /// Covers both linear and tranche schedules. A legacy instance-storage
    /// record is moved to persistent storage by this call. Returns
    /// [`ForgeError::NotFound`] for an unknown or already-expired id.
    fn touch_ttl(env: Env, schedule_id: u64) -> Result<(), soroban_forge_shared_utils::ForgeError>;
}

/// Preview of claimable tokens and tranche/unlock timing.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TranchePreview {
    /// Amount claimable at the evaluation timestamp.
    pub claimable: i128,
    /// Ledger timestamp at which the preview was evaluated.
    pub evaluated_timestamp: u64,
    /// Ledger timestamp of the next unlock boundary, or `None` if fully unlocked or terminal.
    pub next_unlock_timestamp: Option<u64>,
}

/// Type alias for [`TranchePreview`].
pub type ClaimableTranchePreview = TranchePreview;

impl TranchePreview {
    /// Amount claimable at the evaluation timestamp (alias for `claimable`).
    pub fn claimable_amount(&self) -> i128 {
        self.claimable
    }

    /// Evaluated ledger timestamp (alias for `evaluated_timestamp`).
    pub fn evaluated_at(&self) -> u64 {
        self.evaluated_timestamp
    }

    /// Next unlock ledger timestamp (alias for `next_unlock_timestamp`).
    pub fn next_unlock(&self) -> Option<u64> {
        self.next_unlock_timestamp
    }
}

/// Read-only status summary for a linear vesting schedule, exposing its
/// configured cliff alongside live accrual and lifecycle state.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScheduleStatus {
    /// Current derived lifecycle state (`Locked`, `Vesting`, `Completed`, `Revoked`).
    pub status: VestingStatus,
    /// Ledger timestamp at which vesting began (creation time).
    pub start: u64,
    /// Configured cliff offset in seconds from `start` (`0` when no cliff is configured).
    pub cliff: u64,
    /// Absolute ledger timestamp at which the cliff ends (`start + cliff`).
    pub cliff_timestamp: u64,
    /// Total schedule duration in seconds from `start`.
    pub duration: u64,
    /// Amount currently claimable by the active beneficiary.
    pub claimable: i128,
    /// Total amount claimed so far across all beneficiaries.
    pub claimed: i128,
    /// Total token allocation of the schedule.
    pub total_amount: i128,
}

/// Lifecycle state of a vesting schedule.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VestingStatus {
    /// Before the cliff has been reached.
    Locked,
    /// Past the cliff; tokens are vesting linearly.
    Vesting,
    /// Fully vested and claimed.
    Completed,
    /// Schedule was terminated by the funder before completion; the vested
    /// amount at the revocation timestamp is frozen.
    Revoked,
}

/// A single token-vesting schedule.
#[contracttype]
#[derive(Clone, Debug)]
pub struct VestingSchedule {
    /// Party that funded the grant; the only address that may `revoke`.
    pub funder: Address,
    /// Recipient of the vested tokens.
    pub beneficiary: Address,
    /// Token contract whose balance is drawn down.
    pub token: Address,
    /// Total amount to vest linearly between `cliff` and `duration`.
    pub total_amount: i128,
    /// Ledger timestamp at which vesting begins (creation time).
    pub start: u64,
    /// Seconds after `start` at which claims become possible.
    pub cliff: u64,
    /// Seconds after `start` at which the schedule is fully vested.
    pub duration: u64,
    /// Total amount already paid across all beneficiaries.
    pub claimed: i128,
    /// Amount vested when the current beneficiary assignment began.
    pub reassignment_vested: i128,
    /// Amount claimed by the current beneficiary during this assignment.
    pub beneficiary_claimed: i128,
    /// Number of successful beneficiary reassignments.
    pub reassignment_count: u32,
    /// Vested amount frozen at revocation (`Some` exactly when `status` is
    /// `Revoked`); `claim` pays only up to it.
    pub revoked_vested: Option<i128>,
    /// Current lifecycle state.
    pub status: VestingStatus,
}

/// One entry of a tranche schedule's unlock table: an amount that becomes
/// claimable at a fixed offset from the schedule start.
///
/// A grant agreement's "25% at TGE, 25% at +6 months, 50% at +12 months"
/// is three of these, not a ramp.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Tranche {
    /// Seconds after `start` at which this tranche unlocks. Compared as an
    /// offset, so `u64::MAX` is a valid (never-reached) boundary rather than
    /// an overflow.
    pub unlock_at: u64,
    /// Amount that unlocks at `unlock_at`; must be positive.
    pub amount: i128,
}

/// Arguments for creating a single linear vesting schedule via
/// [`create_schedules_batch`](Self::create_schedules_batch).
///
/// Mirrors the scalar arguments of [`create_schedule`](Self::create_schedule)
/// so a batch of identical-shaped grants can be validated and funded in one
/// atomic call.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CreateScheduleArgs {
    /// Recipient of the vested tokens.
    pub beneficiary: Address,
    /// Token contract whose balance is drawn down.
    pub token: Address,
    /// Total amount to vest linearly between `cliff` and `duration`.
    pub total_amount: i128,
    /// Seconds after `start` at which claims become possible.
    pub cliff: u64,
    /// Seconds after `start` at which the schedule is fully vested.
    pub duration: u64,
}

/// A vesting schedule whose unlock table is an explicit list of tranches
/// instead of a cliff-plus-ramp.
///
/// A separate record from [`VestingSchedule`] on purpose: the linear record's
/// wire shape stays untouched, and the two kinds sit under distinct
/// `DataKey` variants while sharing one monotonic id counter.
///
/// ## Revocation
///
/// `revoke_tranche_schedule` freezes the cumulative unlocked amount at the
/// revocation ledger timestamp in `revoked_unlocked`, refunds the locked
/// remainder to `funder` in the same call, and records that refunded total in
/// `refunded_amount`. Tranches already unlocked remain claimable by
/// `beneficiary`; no further tranches unlock, and claiming once the unlocked
/// balance is drained is rejected with [`ForgeError::InvalidInput`].
#[contracttype]
#[derive(Clone, Debug)]
pub struct TrancheSchedule {
    /// Party that funded the grant; the only address that may call
    /// `revoke_tranche_schedule`. Authorizes creation and pays the total in,
    /// mirroring the linear `funder` convention.
    pub funder: Address,
    /// Recipient of the unlocked tokens.
    pub beneficiary: Address,
    /// Token contract whose balance is drawn down.
    pub token: Address,
    /// Sum of every tranche amount; the amount unlocked at the last unlock.
    pub total_amount: i128,
    /// Ledger timestamp the tranche offsets are measured from (creation
    /// time).
    pub start: u64,
    /// The immutable unlock table, ordered by strictly increasing
    /// `unlock_at`. Non-empty and at most [`MAX_TRANCHES`] long.
    pub tranches: Vec<Tranche>,
    /// Amount already claimed by the beneficiary.
    pub claimed: i128,
    /// Unlocked amount frozen at the revocation ledger timestamp (`Some`
    /// exactly when `status` is `Revoked`). `claimable` after revocation
    /// returns `revoked_unlocked - claimed`; nothing further unlocks.
    pub revoked_unlocked: Option<i128>,
    /// Locked remainder refunded to the funder upon revocation (`0` until
    /// revoked).
    pub refunded_amount: i128,
    /// Current lifecycle state.
    pub status: VestingStatus,
}

/// Storage keys.
///
/// Schedule-scoped variants are persistent entries keyed by the shared id
/// space; `Count` and `LegacyIndexEnd` remain instance entries. The variants
/// partition the id space, so an id addresses a linear record or a tranche
/// record, never both. Legacy instance copies of schedule-scoped keys are
/// read only as a migration fallback and removed on the next write.
#[contracttype]
enum DataKey {
    /// The linear vesting record for `u64` id.
    Schedule(u64),
    /// The tranche vesting record for `u64` id, unlock table included.
    TrancheSchedule(u64),
    /// Monotonic id counter, shared by both kinds.
    Count,
    /// Frozen, unclaimed amount owed to a former beneficiary.
    FormerBeneficiaryClaim(u64, Address),
    /// Unvested amount of a revoked linear schedule already refunded to its
    /// funder. Absent until the first refund.
    RevokedRefund(u64),
    BeneficiaryIndex(Address),
    FunderIndex(Address),
    /// Highest ID created before indexing was introduced.
    LegacyIndexEnd,
    /// Pending proposed beneficiary awaiting acceptance.
    PendingBeneficiary(u64),
    /// The cliffed-tranche vesting record for `u64` id.
    TrancheVesting(u64),
}

/// A stored schedule of any kind, as returned by [`Vesting::load`].
enum Stored {
    /// A linear (cliff + ramp) schedule.
    Linear(VestingSchedule),
    /// A tranche (discrete unlock table) schedule.
    Tranche(TrancheSchedule),
    /// A cliffed-tranche (per-tranche ramp) schedule.
    CliffedTranche(TrancheVestingSchedule),
}

/// Maximum number of IDs returned by an index query.
pub const MAX_SCHEDULE_PAGE_SIZE: u32 = 100;

/// The deployable vesting contract.
#[contract]
pub struct Vesting;

#[contractimpl]
impl Vesting {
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

    /// Create a new vesting schedule and return its stable id.
    ///
    /// Requires `total_amount > 0`, `duration > 0`, `cliff <= duration`, and
    /// `funder != beneficiary`. The beneficiary and the funder are both
    /// authorized, and `total_amount` is transferred from the funder into the
    /// contract before the schedule is recorded (transfer before state, as in
    /// `create_schedules_batch`). The funder is the only party that may later
    /// revoke or reassign the schedule.
    pub fn create_schedule(
        env: Env,
        funder: Address,
        beneficiary: Address,
        token: Address,
        total_amount: i128,
        cliff: u64,
        duration: u64,
    ) -> Result<u64, ForgeError> {
        if total_amount <= 0 {
            return Err(ForgeError::InvalidInput);
        }
        if duration == 0 || duration > MAX_VESTING_DURATION {
            return Err(ForgeError::InvalidInput);
        }
        if cliff > duration {
            return Err(ForgeError::InvalidInput);
        }
        if funder == beneficiary {
            return Err(ForgeError::InvalidInput);
        }
        beneficiary.require_auth();
        funder.require_auth();
        transfer_to_contract(&env, &token, &funder, total_amount)?;

        let id = Self::next_id(&env)?;
        let start = env.ledger().timestamp();
        let mut schedule = VestingSchedule {
            funder,
            beneficiary,
            token,
            total_amount,
            start,
            cliff,
            duration,
            claimed: 0,
            reassignment_vested: 0,
            beneficiary_claimed: 0,
            reassignment_count: 0,
            revoked_vested: None,
            status: VestingStatus::Locked,
        };
        // Derive the initial status from time (cliff == 0 starts `Vesting`).
        schedule.status = Self::current_status(&schedule, start)?;
        Self::store_linear(&env, id, &schedule);
        Self::index_schedule(&env, id, &schedule.beneficiary, &schedule.funder);
        Ok(id)
    }

    /// Create a new tranche vesting schedule and return its stable id.
    ///
    /// The funder authorizes the call and the table's total is transferred
    /// from it into the contract before anything is recorded (mirroring
    /// `create_schedule`); it is the only address that may later revoke the
    /// schedule.
    /// `tranches` is the unlock table, ordered by strictly increasing
    /// `unlock_at` offsets in seconds from the creation timestamp. Requires a
    /// non-empty table of at most [`MAX_TRANCHES`] entries, every
    /// `amount > 0`, a cumulative sum that fits in `i128`, and
    /// `funder != beneficiary`; the table is then stored once and treated as
    /// immutable. The beneficiary is authorized at creation time, mirroring
    /// `create_schedule`.
    ///
    /// A first tranche at `unlock_at == 0` is allowed: it unlocks at the
    /// creation timestamp, the "TGE tranche" of a typical grant agreement.
    pub fn create_tranche_schedule(
        env: Env,
        funder: Address,
        beneficiary: Address,
        token: Address,
        tranches: Vec<Tranche>,
    ) -> Result<u64, ForgeError> {
        if funder == beneficiary {
            return Err(ForgeError::InvalidInput);
        }
        let total_amount = Self::validate_tranches(&tranches)?;
        beneficiary.require_auth();
        funder.require_auth();
        transfer_to_contract(&env, &token, &funder, total_amount)?;

        let id = Self::next_id(&env)?;
        let start = env.ledger().timestamp();
        let mut schedule = TrancheSchedule {
            funder,
            beneficiary,
            token,
            total_amount,
            start,
            tranches,
            claimed: 0,
            revoked_unlocked: None,
            refunded_amount: 0,
            status: VestingStatus::Locked,
        };
        // Derive the initial status from time (a table starting at 0 begins
        // `Vesting`, mirroring the linear `cliff == 0` case).
        schedule.status = Self::tranche_status(&schedule, start)?;
        Self::store_tranche(&env, id, &schedule);
        Self::index_schedule(&env, id, &schedule.beneficiary, &schedule.funder);
        Ok(id)
    }

    /// Create a cliffed-tranche vesting schedule and return its stable id.
    ///
    /// Each tranche vests independently: linear from its own `cliff` to its
    /// own `duration`, both offsets in seconds from creation. The funder and
    /// beneficiary authorize creation, the funder pays the table's total into
    /// custody before the record is written, and the id comes from the shared
    /// counter. Emits [`events::TrancheVestingCreated`].
    pub fn create_tranche_vesting_schedule(
        env: Env,
        funder: Address,
        beneficiary: Address,
        token: Address,
        tranches: Vec<VestingTranche>,
    ) -> Result<u64, ForgeError> {
        if funder == beneficiary {
            return Err(ForgeError::InvalidInput);
        }
        let total_amount = Self::validate_vesting_tranches(&tranches)?;
        beneficiary.require_auth();
        funder.require_auth();
        transfer_to_contract(&env, &token, &funder, total_amount)?;

        let id = Self::next_id(&env)?;
        let start = env.ledger().timestamp();
        let mut tranche_claimed = Vec::new(&env);
        for _ in &tranches {
            tranche_claimed.push_back(0_i128);
        }
        let mut schedule = TrancheVestingSchedule {
            funder,
            beneficiary,
            token,
            total_amount,
            start,
            tranches,
            tranche_claimed,
            claimed: 0,
            revoked_vested: None,
            status: VestingStatus::Locked,
        };
        schedule.status = Self::cliffed_tranche_status(&schedule, start)?;
        Self::store_tranche_vesting(&env, id, &schedule);
        Self::index_schedule(&env, id, &schedule.beneficiary, &schedule.funder);
        events::tranche_vesting_created(
            &env,
            id,
            &schedule.beneficiary,
            total_amount,
            schedule.tranches.len(),
        );
        Ok(id)
    }

    /// Create multiple linear vesting schedules in one atomic call.
    ///
    /// See the trait documentation for the validation, funding, and event
    /// semantics.
    pub fn create_schedules_batch(
        env: Env,
        funder: Address,
        schedules: Vec<CreateScheduleArgs>,
    ) -> Result<Vec<u64>, ForgeError> {
        // ---- validation (no state written yet) -------------------------------
        if schedules.is_empty() || schedules.len() > 10 {
            return Err(ForgeError::InvalidInput);
        }

        let token = &schedules.get(0).unwrap().token;
        for args in &schedules {
            if &args.token != token {
                return Err(ForgeError::InvalidInput);
            }
            if args.total_amount <= 0 {
                return Err(ForgeError::InvalidInput);
            }
            if args.duration == 0 || args.duration > MAX_VESTING_DURATION {
                return Err(ForgeError::InvalidInput);
            }
            if args.cliff > args.duration {
                return Err(ForgeError::InvalidInput);
            }
            if funder == args.beneficiary {
                return Err(ForgeError::InvalidInput);
            }
        }

        // Aggregate token amount across the whole batch (checked arithmetic).
        let total_amount: i128 = schedules.iter().try_fold(0i128, |acc, args| {
            acc.checked_add(args.total_amount)
                .ok_or(ForgeError::ArithmeticOverflow)
        })?;

        // ---- funding (transfer-before-state) --------------------------------
        funder.require_auth();
        transfer_to_contract(&env, token, &funder, total_amount)?;

        // ---- record each schedule -----------------------------------------
        let mut ids = Vec::new(&env);
        let start = env.ledger().timestamp();
        for args in &schedules {
            let id = Self::next_id(&env)?;
            let mut schedule = VestingSchedule {
                funder: funder.clone(),
                beneficiary: args.beneficiary.clone(),
                token: args.token.clone(),
                total_amount: args.total_amount,
                start,
                cliff: args.cliff,
                duration: args.duration,
                claimed: 0,
                reassignment_vested: 0,
                beneficiary_claimed: 0,
                reassignment_count: 0,
                revoked_vested: None,
                status: VestingStatus::Locked,
            };
            schedule.status = Self::current_status(&schedule, start)?;
            Self::store_linear(&env, id, &schedule);
            Self::index_schedule(&env, id, &schedule.beneficiary, &schedule.funder);
            events::schedule_created(
                &env,
                id,
                &args.beneficiary,
                args.total_amount,
                args.cliff,
                args.duration,
            );
            ids.push_back(id);
        }

        Ok(ids)
    }

    /// Revoke a linear schedule before completion and permanently stop
    /// further vesting.
    ///
    /// Transitions `Locked | Vesting -> Revoked` and freezes the vested
    /// amount at this ledger timestamp into `revoked_vested`: `claim`
    /// afterwards succeeds only up to that amount, and `claimable` returns
    /// `0` once it is claimed. Pure state-machine logic — no tokens move at
    /// revocation. Requires the `funder` recorded at creation; the
    /// beneficiary cannot revoke.
    ///
    /// # Errors
    ///
    /// * [`ForgeError::NotFound`] — no linear schedule with this id (a
    ///   tranche id is `NotFound` here).
    /// * [`ForgeError::InvalidInput`] — the schedule is `Completed` or
    ///   already `Revoked`; double-revoke is impossible.
    /// * [`ForgeError::Unauthorized`] — the funder authorization is missing
    ///   or invalid (a non-funder caller is rejected at the host).
    pub fn revoke(env: Env, schedule_id: u64) -> Result<(), ForgeError> {
        let mut schedule = Self::load_linear(&env, schedule_id)?;
        schedule.funder.require_auth();
        match schedule.status {
            VestingStatus::Completed | VestingStatus::Revoked => Err(ForgeError::InvalidInput),
            VestingStatus::Locked | VestingStatus::Vesting => {
                let now = env.ledger().timestamp();
                schedule.revoked_vested = Some(Self::vested_amount(&schedule, now)?);
                schedule.status = VestingStatus::Revoked;
                Self::store_linear(&env, schedule_id, &schedule);
                Ok(())
            }
        }
    }

    /// Refund the unvested remainder of a revoked linear schedule to its
    /// funder and return the amount transferred.
    ///
    /// The refundable amount is `total_amount - revoked_vested -
    /// already_refunded`, computed with checked arithmetic. The SEP-41
    /// transfer runs before the refunded total is written, so a failed
    /// transfer records nothing. When nothing is refundable the call returns
    /// `0` without a transfer, a write, or an event, so repeating it can never
    /// pay twice.
    ///
    /// # Errors
    ///
    /// * [`ForgeError::NotFound`] — no linear schedule with this id.
    /// * [`ForgeError::InvalidInput`] — the schedule is not `Revoked`.
    /// * [`ForgeError::ArithmeticOverflow`] — the refundable amount does not
    ///   fit the recorded totals.
    /// * [`ForgeError::TokenTransferFailed`] — the token rejected the refund.
    pub fn refund_revoked(env: Env, schedule_id: u64) -> Result<i128, ForgeError> {
        let schedule = Self::load_linear(&env, schedule_id)?;
        let revoked_vested = match (&schedule.status, schedule.revoked_vested) {
            (VestingStatus::Revoked, Some(frozen)) => frozen,
            _ => return Err(ForgeError::InvalidInput),
        };
        schedule.funder.require_auth();

        let refunded = Self::load_refunded(&env, schedule_id);
        let amount = schedule
            .total_amount
            .checked_sub(revoked_vested)
            .and_then(|unvested| unvested.checked_sub(refunded))
            .filter(|amount| *amount >= 0)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        if amount == 0 {
            return Ok(0);
        }

        transfer_from_contract(&env, &schedule.token, &schedule.funder, amount)?;
        let total_refunded = refunded
            .checked_add(amount)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        Self::store_refunded(&env, schedule_id, total_refunded);
        events::revoked_refunded(&env, schedule_id, &schedule.funder, amount);
        Ok(amount)
    }

    /// Revoke a tranche schedule before all tranches have unlocked, refund
    /// the locked remainder to the funder, and permanently stop further
    /// unlocks.
    ///
    /// Transitions `Locked | Vesting -> Revoked`, freezes the cumulative
    /// unlocked amount at the revocation ledger timestamp in
    /// `revoked_unlocked`, transfers `total_amount - revoked_unlocked` to the
    /// funder before writing storage (transfer-before-state), and records the
    /// refunded amount in `refunded_amount`.
    ///
    /// # Errors
    ///
    /// * [`ForgeError::NotFound`] — no tranche schedule with this id.
    /// * [`ForgeError::InvalidInput`] — the schedule is `Completed`, already
    ///   `Revoked`, or every tranche has already unlocked.
    /// * [`ForgeError::ArithmeticOverflow`] — checked balance subtraction
    ///   failed.
    /// * [`ForgeError::TokenTransferFailed`] — the token contract rejected
    ///   the refund; the schedule is left unchanged.
    pub fn revoke_tranche_schedule(env: Env, schedule_id: u64) -> Result<i128, ForgeError> {
        let mut schedule = Self::load_tranche(&env, schedule_id)?;
        schedule.funder.require_auth();

        if schedule.revoked_unlocked.is_some()
            || matches!(
                schedule.status,
                VestingStatus::Completed | VestingStatus::Revoked
            )
        {
            return Err(ForgeError::InvalidInput);
        }

        let now = env.ledger().timestamp();
        let unlocked_at_revocation = Self::tranche_unlocked(&schedule, now)?;
        if unlocked_at_revocation >= schedule.total_amount {
            return Err(ForgeError::InvalidInput);
        }
        unlocked_at_revocation
            .checked_sub(schedule.claimed)
            .filter(|remaining| *remaining >= 0)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        let locked_remainder = schedule
            .total_amount
            .checked_sub(unlocked_at_revocation)
            .filter(|amount| *amount > 0)
            .ok_or(ForgeError::ArithmeticOverflow)?;

        // Transfer the locked remainder to the funder before writing state
        // (transfer-before-state: a failed transfer leaves the schedule unchanged).
        transfer_from_contract(&env, &schedule.token, &schedule.funder, locked_remainder)?;

        schedule.revoked_unlocked = Some(unlocked_at_revocation);
        schedule.refunded_amount = locked_remainder;
        schedule.status = VestingStatus::Revoked;
        Self::store_tranche(&env, schedule_id, &schedule);

        events::tranche_revoked(
            &env,
            schedule_id,
            &schedule.funder,
            unlocked_at_revocation,
            locked_remainder,
        );
        Ok(locked_remainder)
    }

    /// Reassign only a linear schedule's unvested balance.
    ///
    /// The old beneficiary's vested-but-unclaimed amount is frozen under a
    /// schedule-scoped claim key; cliff and duration remain unchanged.
    ///
    /// # Errors
    ///
    /// * [`ForgeError::NotFound`] — no linear schedule with this id.
    /// * [`ForgeError::InvalidInput`] — the schedule is completed or revoked,
    ///   or the new beneficiary is already the current beneficiary or funder.
    /// * [`ForgeError::Unauthorized`] — the funder's authorization is missing
    ///   or invalid.
    pub fn reassign_beneficiary(
        env: Env,
        schedule_id: u64,
        new_beneficiary: Address,
    ) -> Result<(), ForgeError> {
        let mut schedule = Self::load_linear(&env, schedule_id)?;
        if schedule.revoked_vested.is_some() || schedule.claimed >= schedule.total_amount {
            return Err(ForgeError::InvalidInput);
        }
        if new_beneficiary == schedule.beneficiary || new_beneficiary == schedule.funder {
            return Err(ForgeError::InvalidInput);
        }
        schedule.funder.require_auth();

        let now = env.ledger().timestamp();
        let vested = Self::vested_amount(&schedule, now)?;
        let old_entitlement = vested
            .checked_sub(schedule.reassignment_vested)
            .and_then(|amount| amount.checked_sub(schedule.beneficiary_claimed))
            .ok_or(ForgeError::ArithmeticOverflow)?;
        let reassignment_count = schedule
            .reassignment_count
            .checked_add(1)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        let prior_balance = Self::load_former_claim(&env, schedule_id, &schedule.beneficiary);
        let old_balance = prior_balance
            .checked_add(old_entitlement)
            .ok_or(ForgeError::ArithmeticOverflow)?;

        events::beneficiary_reassigned(
            &env,
            schedule_id,
            &schedule.beneficiary,
            &new_beneficiary,
            old_entitlement,
            reassignment_count,
        );
        if old_balance > 0 {
            Self::store_former_claim(&env, schedule_id, &schedule.beneficiary, old_balance);
        }
        if let Some(legacy_end) = env
            .storage()
            .instance()
            .get::<_, u64>(&DataKey::LegacyIndexEnd)
        {
            if schedule_id > legacy_end {
                let old_index = DataKey::BeneficiaryIndex(schedule.beneficiary.clone());
                let mut ids = Self::read_index(&env, &old_index);
                if let Ok(position) = ids.binary_search(schedule_id) {
                    ids.remove(position);
                    Self::write_index(&env, &old_index, &ids);
                }
                Self::insert_index(
                    &env,
                    DataKey::BeneficiaryIndex(new_beneficiary.clone()),
                    schedule_id,
                );
            }
        }
        schedule.beneficiary = new_beneficiary;
        schedule.reassignment_vested = vested;
        schedule.beneficiary_claimed = 0;
        schedule.reassignment_count = reassignment_count;
        Self::store_linear(&env, schedule_id, &schedule);
        // An offer made before this reassignment must not override it later.
        if let Some(pending) = Self::load_pending(&env, schedule_id) {
            Self::remove_pending(&env, schedule_id);
            events::reassignment_cancelled(&env, schedule_id, &schedule.funder, &pending);
        }
        Ok(())
    }

    /// Propose reassignment with funder authorization and store a pending beneficiary.
    ///
    /// * [`ForgeError::NotFound`] — no linear schedule with this id.
    /// * [`ForgeError::InvalidInput`] — the schedule is completed or revoked,
    ///   or the new beneficiary is already the current beneficiary or funder.
    /// * [`ForgeError::Unauthorized`] — the funder's authorization is missing or invalid.
    pub fn propose_reassignment(
        env: Env,
        schedule_id: u64,
        new_beneficiary: Address,
    ) -> Result<(), ForgeError> {
        let schedule = Self::load_linear(&env, schedule_id)?;
        if schedule.revoked_vested.is_some() || schedule.claimed >= schedule.total_amount {
            return Err(ForgeError::InvalidInput);
        }
        if new_beneficiary == schedule.beneficiary || new_beneficiary == schedule.funder {
            return Err(ForgeError::InvalidInput);
        }
        schedule.funder.require_auth();

        Self::store_pending(&env, schedule_id, &new_beneficiary);

        events::reassignment_proposed(
            &env,
            schedule_id,
            &schedule.funder,
            &schedule.beneficiary,
            &new_beneficiary,
        );
        Ok(())
    }

    /// Read the currently proposed pending beneficiary for `schedule_id`.
    pub fn pending_beneficiary(env: Env, schedule_id: u64) -> Result<Option<Address>, ForgeError> {
        let _schedule = Self::load_linear(&env, schedule_id)?;
        Ok(Self::load_pending(&env, schedule_id))
    }

    /// Cancel a pending reassignment proposal.
    ///
    /// Requires funder authorization. Clears the pending proposal.
    pub fn cancel_reassignment(env: Env, schedule_id: u64) -> Result<(), ForgeError> {
        let schedule = Self::load_linear(&env, schedule_id)?;
        let pending = Self::load_pending(&env, schedule_id).ok_or(ForgeError::InvalidInput)?;
        schedule.funder.require_auth();

        Self::remove_pending(&env, schedule_id);

        events::reassignment_cancelled(&env, schedule_id, &schedule.funder, &pending);
        Ok(())
    }

    /// Accept a proposed reassignment.
    ///
    /// Only the pending beneficiary can accept.
    pub fn accept_reassignment(env: Env, schedule_id: u64) -> Result<(), ForgeError> {
        let mut schedule = Self::load_linear(&env, schedule_id)?;
        if schedule.revoked_vested.is_some() || schedule.claimed >= schedule.total_amount {
            return Err(ForgeError::InvalidInput);
        }
        let pending = Self::load_pending(&env, schedule_id).ok_or(ForgeError::InvalidInput)?;
        pending.require_auth();

        let now = env.ledger().timestamp();
        let vested = Self::vested_amount(&schedule, now)?;
        let old_entitlement = vested
            .checked_sub(schedule.reassignment_vested)
            .and_then(|amount| amount.checked_sub(schedule.beneficiary_claimed))
            .ok_or(ForgeError::ArithmeticOverflow)?;
        let reassignment_count = schedule
            .reassignment_count
            .checked_add(1)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        let prior_balance = Self::load_former_claim(&env, schedule_id, &schedule.beneficiary);
        let old_balance = prior_balance
            .checked_add(old_entitlement)
            .ok_or(ForgeError::ArithmeticOverflow)?;

        events::beneficiary_reassigned(
            &env,
            schedule_id,
            &schedule.beneficiary,
            &pending,
            old_entitlement,
            reassignment_count,
        );
        if old_balance > 0 {
            Self::store_former_claim(&env, schedule_id, &schedule.beneficiary, old_balance);
        }
        if let Some(legacy_end) = env
            .storage()
            .instance()
            .get::<_, u64>(&DataKey::LegacyIndexEnd)
        {
            if schedule_id > legacy_end {
                let old_index = DataKey::BeneficiaryIndex(schedule.beneficiary.clone());
                let mut ids = Self::read_index(&env, &old_index);
                if let Ok(position) = ids.binary_search(schedule_id) {
                    ids.remove(position);
                    Self::write_index(&env, &old_index, &ids);
                }
                Self::insert_index(
                    &env,
                    DataKey::BeneficiaryIndex(pending.clone()),
                    schedule_id,
                );
            }
        }
        schedule.beneficiary = pending;
        schedule.reassignment_vested = vested;
        schedule.beneficiary_claimed = 0;
        schedule.reassignment_count = reassignment_count;
        Self::store_linear(&env, schedule_id, &schedule);
        Self::remove_pending(&env, schedule_id);
        Ok(())
    }

    /// List schedule IDs in creation order for the current beneficiary.
    pub fn schedules_for_beneficiary(
        env: Env,
        beneficiary: Address,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<u64>, ForgeError> {
        Self::index_page(&env, DataKey::BeneficiaryIndex(beneficiary), offset, limit)
    }

    /// List schedule IDs in creation order for the recorded funder.
    pub fn schedules_for_funder(
        env: Env,
        funder: Address,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<u64>, ForgeError> {
        Self::index_page(&env, DataKey::FunderIndex(funder), offset, limit)
    }

    /// Read the full linear schedule record (read-only view; no state
    /// change).
    ///
    /// Mirrors `get_tranche_schedule`: the stored record, unchanged. A
    /// tranche id is `NotFound` here; use `get_tranche_schedule` for those.
    pub fn get_schedule(env: Env, schedule_id: u64) -> Result<VestingSchedule, ForgeError> {
        Self::load_linear(&env, schedule_id)
    }

    /// Read the full tranche schedule record, unlock table included
    /// (read-only view; no state change).
    pub fn get_tranche_schedule(env: Env, schedule_id: u64) -> Result<TrancheSchedule, ForgeError> {
        Self::load_tranche(&env, schedule_id)
    }

    /// Read the full cliffed-tranche schedule record (read-only view).
    pub fn get_tranche_vesting_schedule(
        env: Env,
        schedule_id: u64,
    ) -> Result<TrancheVestingSchedule, ForgeError> {
        Self::load_tranche_vesting(&env, schedule_id)
    }

    /// Claim the vested-but-unclaimed amount.
    ///
    /// Requires the beneficiary. Works for every schedule kind — the id
    /// resolves to a linear, discrete-tranche, or cliffed-tranche record and
    /// the matching math runs. Returns exactly what vested since the last
    /// claim (or `0` when nothing is claimable), so repeated claims can never
    /// overpay or underpay. On a `Revoked` linear schedule only the amount
    /// frozen at revocation is payable; a drained revoked schedule claims `0`
    /// with no transfer.
    ///
    /// Ordering: the SEP-41 transfer runs **before** the schedule write —
    /// see the module docs. A zero-claim call returns before either.
    pub fn claim(env: Env, schedule_id: u64) -> Result<i128, ForgeError> {
        let now = env.ledger().timestamp();
        match Self::load(&env, schedule_id)? {
            Stored::Linear(schedule) => {
                let beneficiary = schedule.beneficiary.clone();
                Self::settle_linear(&env, schedule_id, schedule, beneficiary, now)
            }
            Stored::Tranche(schedule) => {
                let beneficiary = schedule.beneficiary.clone();
                Self::settle_tranche(&env, schedule_id, schedule, beneficiary, now)
            }
            Stored::CliffedTranche(schedule) => {
                let beneficiary = schedule.beneficiary.clone();
                Self::settle_cliffed_tranche(&env, schedule_id, schedule, beneficiary, now)
            }
        }
    }

    /// Claim for an explicit beneficiary, including a frozen former balance.
    pub fn claim_for(env: Env, schedule_id: u64, beneficiary: Address) -> Result<i128, ForgeError> {
        let now = env.ledger().timestamp();
        match Self::load(&env, schedule_id)? {
            Stored::Linear(schedule) => {
                Self::settle_linear(&env, schedule_id, schedule, beneficiary, now)
            }
            Stored::Tranche(schedule) => {
                Self::settle_tranche(&env, schedule_id, schedule, beneficiary, now)
            }
            Stored::CliffedTranche(schedule) => {
                Self::settle_cliffed_tranche(&env, schedule_id, schedule, beneficiary, now)
            }
        }
    }

    /// Claim only one tranche of a cliffed-tranche schedule.
    ///
    /// Requires the current beneficiary. Pays that tranche's vested-but-
    /// unclaimed amount and leaves every other tranche untouched; emits
    /// [`events::TrancheClaimed`] when a non-zero amount is paid.
    pub fn claim_tranche(
        env: Env,
        schedule_id: u64,
        tranche_index: u32,
    ) -> Result<i128, ForgeError> {
        let now = env.ledger().timestamp();
        let mut schedule = Self::load_tranche_vesting(&env, schedule_id)?;
        let index = Self::checked_tranche_index(&schedule, tranche_index)?;
        let beneficiary = schedule.beneficiary.clone();
        let amount = Self::cliffed_tranche_claimable(&schedule, index, now)?;
        if !Self::authorize_and_pay(&env, &beneficiary, &schedule.token, amount)? {
            return Ok(0);
        }
        Self::record_cliffed_tranche_claim(&mut schedule, index, now)?;
        Self::store_tranche_vesting(&env, schedule_id, &schedule);
        events::tranche_claimed(&env, schedule_id, index, &beneficiary, amount);
        Ok(amount)
    }

    /// Amount currently claimable from one tranche (read-only view).
    pub fn claimable_tranche(
        env: Env,
        schedule_id: u64,
        tranche_index: u32,
    ) -> Result<i128, ForgeError> {
        let now = env.ledger().timestamp();
        let schedule = Self::load_tranche_vesting(&env, schedule_id)?;
        let index = Self::checked_tranche_index(&schedule, tranche_index)?;
        Self::cliffed_tranche_claimable(&schedule, index, now)
    }

    /// Amount currently claimable (read-only view; no state change).
    ///
    /// On a `Revoked` linear schedule this is the frozen vested amount minus
    /// what has been claimed — `0` once that amount is claimed.
    pub fn claimable(env: Env, schedule_id: u64) -> Result<i128, ForgeError> {
        let now = env.ledger().timestamp();
        match Self::load(&env, schedule_id)? {
            Stored::Linear(schedule) => {
                Self::linear_claimable_for(&env, schedule_id, &schedule, &schedule.beneficiary, now)
            }
            Stored::Tranche(schedule) => Self::tranche_claimable(&schedule, now),
            Stored::CliffedTranche(schedule) => {
                Self::cliffed_tranche_total_claimable(&schedule, now)
            }
        }
    }

    /// Amount currently claimable by the explicit beneficiary.
    pub fn claimable_for(
        env: Env,
        schedule_id: u64,
        beneficiary: Address,
    ) -> Result<i128, ForgeError> {
        let now = env.ledger().timestamp();
        match Self::load(&env, schedule_id)? {
            Stored::Linear(schedule) => {
                Self::linear_claimable_for(&env, schedule_id, &schedule, &beneficiary, now)
            }
            Stored::Tranche(schedule) => {
                if beneficiary == schedule.beneficiary {
                    Self::tranche_claimable(&schedule, now)
                } else {
                    Ok(0)
                }
            }
            Stored::CliffedTranche(schedule) => {
                if beneficiary == schedule.beneficiary {
                    Self::cliffed_tranche_total_claimable(&schedule, now)
                } else {
                    Ok(0)
                }
            }
        }
    }

    /// Read the current lifecycle status (read-only view).
    ///
    /// The status is derived from the ledger time and claimed amount rather
    /// than the stored field, so it is always current between claims. A
    /// revoked schedule reports `Revoked` regardless of ledger time.
    pub fn get_status(env: Env, schedule_id: u64) -> Result<VestingStatus, ForgeError> {
        let now = env.ledger().timestamp();
        match Self::load(&env, schedule_id)? {
            Stored::Linear(schedule) => Self::current_status(&schedule, now),
            Stored::Tranche(schedule) => Self::tranche_status(&schedule, now),
            Stored::CliffedTranche(schedule) => Self::cliffed_tranche_status(&schedule, now),
        }
    }

    /// Read-only preview of claimable tokens and next unlock timestamp.
    ///
    /// Matches the amount `claim` would transfer at the same ledger time.
    /// Completed and revoked schedules return documented terminal values:
    /// `next_unlock_timestamp: None`, with `claimable: 0` for completed schedules
    /// and the remaining frozen balance (or `0`) for revoked schedules.
    pub fn preview_claimable(env: Env, schedule_id: u64) -> Result<TranchePreview, ForgeError> {
        let now = env.ledger().timestamp();
        Self::preview_schedule_at(&env, schedule_id, now)
    }

    /// Alias for [`preview_claimable`](Self::preview_claimable).
    pub fn preview_tranche(env: Env, schedule_id: u64) -> Result<TranchePreview, ForgeError> {
        Self::preview_claimable(env, schedule_id)
    }

    /// Derive the claimable preview at ledger timestamp `now`.
    fn preview_schedule_at(
        env: &Env,
        schedule_id: u64,
        now: u64,
    ) -> Result<TranchePreview, ForgeError> {
        match Self::load(env, schedule_id)? {
            Stored::Linear(schedule) => {
                let claimable = Self::linear_claimable_for(
                    env,
                    schedule_id,
                    &schedule,
                    &schedule.beneficiary,
                    now,
                )?;

                // Revoked schedules return documented terminal values:
                // claimable is the remaining frozen amount (or 0 once claimed),
                // evaluated_timestamp is now, and next_unlock_timestamp is None.
                if schedule.revoked_vested.is_some() || schedule.status == VestingStatus::Revoked {
                    return Ok(TranchePreview {
                        claimable,
                        evaluated_timestamp: now,
                        next_unlock_timestamp: None,
                    });
                }

                // Completed schedules return documented terminal values:
                // claimable is 0, evaluated_timestamp is now, and next_unlock_timestamp is None.
                if schedule.claimed >= schedule.total_amount
                    || schedule.status == VestingStatus::Completed
                {
                    return Ok(TranchePreview {
                        claimable: 0,
                        evaluated_timestamp: now,
                        next_unlock_timestamp: None,
                    });
                }

                let cliff_time = schedule
                    .start
                    .checked_add(schedule.cliff)
                    .ok_or(ForgeError::ArithmeticOverflow)?;
                let end_time = schedule
                    .start
                    .checked_add(schedule.duration)
                    .ok_or(ForgeError::ArithmeticOverflow)?;

                let next_unlock_timestamp = if now < cliff_time {
                    Some(cliff_time)
                } else if now < end_time {
                    Some(end_time)
                } else {
                    None
                };

                Ok(TranchePreview {
                    claimable,
                    evaluated_timestamp: now,
                    next_unlock_timestamp,
                })
            }
            Stored::Tranche(schedule) => {
                let claimable = if schedule.claimed >= schedule.total_amount
                    || schedule.status == VestingStatus::Completed
                {
                    0
                } else {
                    Self::tranche_claimable(&schedule, now)?
                };

                // Completed or revoked schedules return documented terminal values.
                if schedule.claimed >= schedule.total_amount
                    || schedule.status == VestingStatus::Completed
                    || schedule.status == VestingStatus::Revoked
                {
                    return Ok(TranchePreview {
                        claimable,
                        evaluated_timestamp: now,
                        next_unlock_timestamp: None,
                    });
                }

                let elapsed = Self::elapsed_since(schedule.start, now);
                let mut next_unlock_timestamp: Option<u64> = None;
                for tranche in schedule.tranches.iter() {
                    if tranche.unlock_at > elapsed {
                        let unlock_time = schedule
                            .start
                            .checked_add(tranche.unlock_at)
                            .ok_or(ForgeError::ArithmeticOverflow)?;
                        next_unlock_timestamp = Some(unlock_time);
                        break;
                    }
                }

                Ok(TranchePreview {
                    claimable,
                    evaluated_timestamp: now,
                    next_unlock_timestamp,
                })
            }
            Stored::CliffedTranche(schedule) => {
                if schedule.claimed >= schedule.total_amount
                    || schedule.status == VestingStatus::Completed
                {
                    return Ok(TranchePreview {
                        claimable: 0,
                        evaluated_timestamp: now,
                        next_unlock_timestamp: None,
                    });
                }
                let claimable = Self::cliffed_tranche_total_claimable(&schedule, now)?;
                let elapsed = Self::elapsed_since(schedule.start, now);
                let mut next_unlock_timestamp = None;
                for tranche in schedule.tranches.iter() {
                    let boundary = if elapsed < tranche.cliff {
                        Some(tranche.cliff)
                    } else if elapsed < tranche.duration {
                        Some(tranche.duration)
                    } else {
                        None
                    };
                    if let Some(offset) = boundary {
                        let timestamp = schedule
                            .start
                            .checked_add(offset)
                            .ok_or(ForgeError::ArithmeticOverflow)?;
                        next_unlock_timestamp = Some(match next_unlock_timestamp {
                            Some(current) if current <= timestamp => current,
                            _ => timestamp,
                        });
                    }
                }
                Ok(TranchePreview {
                    claimable,
                    evaluated_timestamp: now,
                    next_unlock_timestamp,
                })
            }
        }
    }

    /// Read the derived status summary of a linear schedule, exposing the
    /// configured cliff duration and cliff timestamp alongside live claimable
    /// and claimed amounts (read-only view).
    pub fn get_schedule_status(env: Env, schedule_id: u64) -> Result<ScheduleStatus, ForgeError> {
        let schedule = Self::load_linear(&env, schedule_id)?;
        let now = env.ledger().timestamp();
        let status = Self::current_status(&schedule, now)?;
        let cliff_timestamp = schedule
            .start
            .checked_add(schedule.cliff)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        let claimable =
            Self::linear_claimable_for(&env, schedule_id, &schedule, &schedule.beneficiary, now)?;
        Ok(ScheduleStatus {
            status,
            start: schedule.start,
            cliff: schedule.cliff,
            cliff_timestamp,
            duration: schedule.duration,
            claimable,
            claimed: schedule.claimed,
            total_amount: schedule.total_amount,
        })
    }

    /// Load a schedule of any kind by id.
    ///
    /// The kinds occupy distinct [`DataKey`] variants under one id counter,
    /// so each read is attempted in turn until one matches.
    fn load(env: &Env, schedule_id: u64) -> Result<Stored, ForgeError> {
        if let Ok(schedule) = Self::load_linear(env, schedule_id) {
            return Ok(Stored::Linear(schedule));
        }
        if let Ok(schedule) = Self::load_tranche(env, schedule_id) {
            return Ok(Stored::Tranche(schedule));
        }
        if let Ok(schedule) = Self::load_tranche_vesting(env, schedule_id) {
            return Ok(Stored::CliffedTranche(schedule));
        }
        Err(ForgeError::NotFound)
    }

    /// Extend the persistent TTL of a schedule without changing its business
    /// state (permissionless keeper entrypoint). Covers linear and tranche
    /// schedules of either storage generation; an unknown or expired id is
    /// [`ForgeError::NotFound`].
    pub fn touch_ttl(env: Env, schedule_id: u64) -> Result<(), ForgeError> {
        Self::touch_schedule_ttl(&env, schedule_id)
    }

    /// Settle a claim against a linear schedule: transfer-before-state, then
    /// record `claimed` and the derived status.
    fn settle_linear(
        env: &Env,
        schedule_id: u64,
        mut schedule: VestingSchedule,
        beneficiary: Address,
        now: u64,
    ) -> Result<i128, ForgeError> {
        let amount = Self::linear_claimable_for(env, schedule_id, &schedule, &beneficiary, now)?;
        if !Self::authorize_and_pay(env, &beneficiary, &schedule.token, amount)? {
            return Ok(0);
        }
        let former_balance = Self::load_former_claim(env, schedule_id, &beneficiary);
        if former_balance > 0 {
            Self::store_former_claim(env, schedule_id, &beneficiary, 0);
        }
        if beneficiary == schedule.beneficiary {
            let current_accrual = Self::current_beneficiary_accrual(&schedule, now)?;
            schedule.beneficiary_claimed = schedule
                .beneficiary_claimed
                .checked_add(current_accrual)
                .ok_or(ForgeError::ArithmeticOverflow)?;
        }
        schedule.claimed = schedule
            .claimed
            .checked_add(amount)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        schedule.status = Self::current_status(&schedule, now)?;
        Self::store_linear(env, schedule_id, &schedule);
        Ok(amount)
    }

    /// Settle a claim against a tranche schedule: the same
    /// transfer-before-state discipline as [`Self::settle_linear`], over the
    /// unlock table's step function.
    ///
    /// On a revoked tranche schedule, tranches unlocked at revocation remain
    /// claimable; once no unlocked remainder is left, claiming locked tranches
    /// is rejected with [`ForgeError::InvalidInput`].
    fn settle_tranche(
        env: &Env,
        schedule_id: u64,
        mut schedule: TrancheSchedule,
        beneficiary: Address,
        now: u64,
    ) -> Result<i128, ForgeError> {
        let amount = if beneficiary == schedule.beneficiary {
            Self::tranche_claimable(&schedule, now)?
        } else {
            0
        };
        if schedule.revoked_unlocked.is_some() && amount == 0 {
            beneficiary.require_auth();
            return Err(ForgeError::InvalidInput);
        }
        if !Self::authorize_and_pay(env, &beneficiary, &schedule.token, amount)? {
            return Ok(0);
        }
        schedule.claimed = schedule
            .claimed
            .checked_add(amount)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        schedule.status = Self::tranche_status(&schedule, now)?;
        Self::store_tranche(env, schedule_id, &schedule);
        Ok(amount)
    }

    /// Settle an aggregate claim against a cliffed-tranche schedule: pay the
    /// sum of every tranche's newly vested amount, then record each tranche's
    /// share before writing the record.
    fn settle_cliffed_tranche(
        env: &Env,
        schedule_id: u64,
        mut schedule: TrancheVestingSchedule,
        beneficiary: Address,
        now: u64,
    ) -> Result<i128, ForgeError> {
        let amount = if beneficiary == schedule.beneficiary {
            Self::cliffed_tranche_total_claimable(&schedule, now)?
        } else {
            0
        };
        if !Self::authorize_and_pay(env, &beneficiary, &schedule.token, amount)? {
            return Ok(0);
        }
        for index in 0..schedule.tranche_claimed.len() {
            let delta = Self::cliffed_tranche_claimable(&schedule, index, now)?;
            if delta > 0 {
                let next = schedule
                    .tranche_claimed
                    .get(index)
                    .unwrap_or(0)
                    .checked_add(delta)
                    .ok_or(ForgeError::ArithmeticOverflow)?;
                schedule.tranche_claimed.set(index, next);
                events::tranche_claimed(env, schedule_id, index, &beneficiary, delta);
            }
        }
        schedule.claimed = schedule
            .claimed
            .checked_add(amount)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        schedule.status = Self::cliffed_tranche_status(&schedule, now)?;
        Self::store_tranche_vesting(env, schedule_id, &schedule);
        Ok(amount)
    }

    /// Authorize the beneficiary, then pay `amount` from this contract.
    ///
    /// Returns `Ok(true)` when a transfer ran and `Ok(false)` when `amount` is
    /// zero, so a zero claim exits without ever issuing an empty transfer.
    /// The payment happens here — before the caller's state write — so a
    /// failed transfer leaves the schedule's `claimed`/`status` untouched.
    fn authorize_and_pay(
        env: &Env,
        beneficiary: &Address,
        token: &Address,
        amount: i128,
    ) -> Result<bool, ForgeError> {
        // A revoked schedule needs no separate gate here: revocation freezes
        // the vested amount, so the payable amount below goes to zero once
        // the frozen remainder is claimed.
        beneficiary.require_auth();
        if amount == 0 {
            return Ok(false);
        }
        transfer_from_contract(env, token, beneficiary, amount)?;
        Ok(true)
    }

    /// Validate an unlock table and return the sum of its amounts.
    ///
    /// Rejects an empty table, one longer than [`MAX_TRANCHES`], a
    /// non-positive amount, and an offset that does not strictly increase
    /// (a repeat or a rewind), and checks the cumulative sum so a table
    /// totalling past `i128::MAX` never reaches storage. The first offset is
    /// unconstrained; only the ordering between entries is.
    fn validate_tranches(tranches: &Vec<Tranche>) -> Result<i128, ForgeError> {
        if tranches.is_empty() || tranches.len() > MAX_TRANCHES {
            return Err(ForgeError::InvalidInput);
        }
        let mut total: i128 = 0;
        let mut previous_unlock: Option<u64> = None;
        for tranche in tranches.iter() {
            if tranche.amount <= 0 {
                return Err(ForgeError::InvalidInput);
            }
            if let Some(previous) = previous_unlock {
                if tranche.unlock_at <= previous {
                    return Err(ForgeError::InvalidInput);
                }
            }
            previous_unlock = Some(tranche.unlock_at);
            total = total
                .checked_add(tranche.amount)
                .ok_or(ForgeError::ArithmeticOverflow)?;
        }
        Ok(total)
    }

    /// Validate a cliffed-tranche table and return the sum of its amounts.
    fn validate_vesting_tranches(tranches: &Vec<VestingTranche>) -> Result<i128, ForgeError> {
        if tranches.is_empty() || tranches.len() > MAX_TRANCHES {
            return Err(ForgeError::InvalidInput);
        }
        let mut total: i128 = 0;
        for tranche in tranches.iter() {
            if tranche.amount <= 0
                || tranche.duration == 0
                || tranche.duration > MAX_VESTING_DURATION
                || tranche.cliff > tranche.duration
            {
                return Err(ForgeError::InvalidInput);
            }
            total = total
                .checked_add(tranche.amount)
                .ok_or(ForgeError::ArithmeticOverflow)?;
        }
        Ok(total)
    }

    fn checked_tranche_index(
        schedule: &TrancheVestingSchedule,
        tranche_index: u32,
    ) -> Result<u32, ForgeError> {
        if tranche_index >= schedule.tranches.len() {
            return Err(ForgeError::TrancheIndexOutOfRange);
        }
        Ok(tranche_index)
    }

    /// Update one tranche's claimed counter and the aggregate claimed/status
    /// after a per-tranche transfer has already succeeded.
    fn record_cliffed_tranche_claim(
        schedule: &mut TrancheVestingSchedule,
        index: u32,
        now: u64,
    ) -> Result<(), ForgeError> {
        let delta = Self::cliffed_tranche_claimable(schedule, index, now)?;
        let next = schedule
            .tranche_claimed
            .get(index)
            .unwrap_or(0)
            .checked_add(delta)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        schedule.tranche_claimed.set(index, next);
        schedule.claimed = schedule
            .claimed
            .checked_add(delta)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        schedule.status = Self::cliffed_tranche_status(schedule, now)?;
        Ok(())
    }

    /// Vested amount of one cliffed tranche at `now`, using floor division.
    fn cliffed_tranche_vested(tranche: &VestingTranche, elapsed: u64) -> Result<i128, ForgeError> {
        if elapsed < tranche.cliff {
            return Ok(0);
        }
        if elapsed >= tranche.duration {
            return Ok(tranche.amount);
        }
        let period = tranche.duration - tranche.cliff;
        if period == 0 {
            return Ok(tranche.amount);
        }
        let since_cliff = elapsed - tranche.cliff;
        tranche
            .amount
            .checked_mul(i128::from(since_cliff))
            .ok_or(ForgeError::ArithmeticOverflow)?;
        soroban_forge_shared_utils::math::mul_div_floor(
            tranche.amount,
            i128::from(since_cliff),
            i128::from(period),
        )
    }

    /// Claimable amount of one cliffed tranche (vested minus already claimed).
    fn cliffed_tranche_claimable(
        schedule: &TrancheVestingSchedule,
        index: u32,
        now: u64,
    ) -> Result<i128, ForgeError> {
        let tranche = schedule
            .tranches
            .get(index)
            .ok_or(ForgeError::TrancheIndexOutOfRange)?;
        let elapsed = Self::elapsed_since(schedule.start, now);
        let vested = Self::cliffed_tranche_vested(&tranche, elapsed)?;
        let claimed = schedule.tranche_claimed.get(index).unwrap_or(0);
        vested
            .checked_sub(claimed)
            .filter(|amount| *amount >= 0)
            .ok_or(ForgeError::ArithmeticOverflow)
    }

    /// Sum of every cliffed tranche's claimable amount at `now`.
    fn cliffed_tranche_total_claimable(
        schedule: &TrancheVestingSchedule,
        now: u64,
    ) -> Result<i128, ForgeError> {
        let mut total: i128 = 0;
        for index in 0..schedule.tranches.len() {
            total = total
                .checked_add(Self::cliffed_tranche_claimable(schedule, index, now)?)
                .ok_or(ForgeError::ArithmeticOverflow)?;
        }
        Ok(total)
    }

    /// Lifecycle status of a cliffed-tranche schedule: `Locked` before the
    /// earliest cliff, `Vesting` after it, `Completed` once fully claimed.
    fn cliffed_tranche_status(
        schedule: &TrancheVestingSchedule,
        now: u64,
    ) -> Result<VestingStatus, ForgeError> {
        if schedule.revoked_vested.is_some() {
            return Ok(VestingStatus::Revoked);
        }
        if schedule.claimed >= schedule.total_amount {
            return Ok(VestingStatus::Completed);
        }
        let elapsed = Self::elapsed_since(schedule.start, now);
        let first_cliff = schedule
            .tranches
            .iter()
            .map(|tranche| tranche.cliff)
            .min()
            .unwrap_or(0);
        if elapsed < first_cliff {
            return Ok(VestingStatus::Locked);
        }
        Ok(VestingStatus::Vesting)
    }

    fn index_schedule(env: &Env, id: u64, beneficiary: &Address, funder: &Address) {
        Self::insert_index(env, DataKey::BeneficiaryIndex(beneficiary.clone()), id);
        Self::insert_index(env, DataKey::FunderIndex(funder.clone()), id);
    }

    fn read_index(env: &Env, key: &DataKey) -> Vec<u64> {
        env.storage()
            .persistent()
            .get(key)
            .unwrap_or_else(|| Vec::new(env))
    }

    fn write_index(env: &Env, key: &DataKey, ids: &Vec<u64>) {
        env.storage().persistent().set(key, ids);
        soroban_forge_shared_utils::bump_entry(env, key);
    }

    fn insert_index(env: &Env, key: DataKey, id: u64) {
        let mut ids = Self::read_index(env, &key);
        if let Err(position) = ids.binary_search(id) {
            ids.insert(position, id);
            Self::write_index(env, &key, &ids);
        }
    }

    fn index_page(
        env: &Env,
        key: DataKey,
        mut offset: u32,
        limit: u32,
    ) -> Result<Vec<u64>, ForgeError> {
        if !(1..=MAX_SCHEDULE_PAGE_SIZE).contains(&limit) {
            return Err(ForgeError::InvalidInput);
        }

        let instance = env.storage().instance();
        let legacy_end = instance
            .get(&DataKey::LegacyIndexEnd)
            .unwrap_or_else(|| instance.get(&DataKey::Count).unwrap_or(0u64));
        let mut page = Vec::new(env);
        // Upgraded contracts read pre-index schedules from their original keys.
        for id in 1..=legacy_end {
            let matches = match Self::load(env, id) {
                Ok(Stored::Linear(schedule)) => match &key {
                    DataKey::BeneficiaryIndex(owner) => schedule.beneficiary == *owner,
                    DataKey::FunderIndex(owner) => schedule.funder == *owner,
                    _ => false,
                },
                Ok(Stored::Tranche(schedule)) => match &key {
                    DataKey::BeneficiaryIndex(owner) => schedule.beneficiary == *owner,
                    DataKey::FunderIndex(owner) => schedule.funder == *owner,
                    _ => false,
                },
                Ok(Stored::CliffedTranche(schedule)) => match &key {
                    DataKey::BeneficiaryIndex(owner) => schedule.beneficiary == *owner,
                    DataKey::FunderIndex(owner) => schedule.funder == *owner,
                    _ => false,
                },
                Err(_) => false,
            };
            if matches {
                if offset > 0 {
                    offset -= 1;
                } else {
                    page.push_back(id);
                    if page.len() == limit {
                        return Ok(page);
                    }
                }
            }
        }

        let ids = Self::read_index(env, &key);
        if offset < ids.len() {
            let end = offset.saturating_add(limit - page.len()).min(ids.len());
            page.append(&ids.slice(offset..end));
        }
        Ok(page)
    }

    /// Allocate the next monotonic schedule id.
    fn next_id(env: &Env) -> Result<u64, ForgeError> {
        let count: u64 = env.storage().instance().get(&DataKey::Count).unwrap_or(0);
        let id = count.checked_add(1).ok_or(ForgeError::ArithmeticOverflow)?;
        let storage = env.storage().instance();
        if !storage.has(&DataKey::LegacyIndexEnd) {
            storage.set(&DataKey::LegacyIndexEnd, &count);
        }
        storage.set(&DataKey::Count, &id);
        Ok(id)
    }

    /// Derive the lifecycle status from ledger time and claimed amount.
    ///
    /// `Revoked` overrides the time/claimed derivation: a frozen schedule
    /// stays `Revoked` even while its frozen remainder is unclaimed.
    fn current_status(schedule: &VestingSchedule, now: u64) -> Result<VestingStatus, ForgeError> {
        if schedule.revoked_vested.is_some() {
            return Ok(VestingStatus::Revoked);
        }
        if schedule.claimed >= schedule.total_amount {
            return Ok(VestingStatus::Completed);
        }
        let cliff_time = schedule
            .start
            .checked_add(schedule.cliff)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        if now < cliff_time {
            return Ok(VestingStatus::Locked);
        }
        Ok(VestingStatus::Vesting)
    }

    /// Vested amount at ledger time `now`, using floor division so claims
    /// never round up.
    ///
    /// A revoked schedule stopped accruing at its revocation timestamp, so
    /// the frozen amount is returned for every later time.
    fn vested_amount(schedule: &VestingSchedule, now: u64) -> Result<i128, ForgeError> {
        if let Some(frozen) = schedule.revoked_vested {
            return Ok(frozen);
        }
        let cliff_time = schedule
            .start
            .checked_add(schedule.cliff)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        if now < cliff_time {
            return Ok(0);
        }
        let end_time = schedule
            .start
            .checked_add(schedule.duration)
            .ok_or(ForgeError::ArithmeticOverflow)?;
        if now >= end_time {
            return Ok(schedule.total_amount);
        }

        // `cliff <= duration` is enforced at creation, so the period is
        // non-negative; a zero period (cliff == duration) means everything
        // vests at once, which the `now >= end_time` branch above already
        // returned. Guard defensively against division by zero.
        let period = end_time - cliff_time;
        if period == 0 {
            return Ok(schedule.total_amount);
        }
        let elapsed = now - cliff_time;
        // Preserve the overflow error exposed by existing linear schedules.
        schedule
            .total_amount
            .checked_mul(i128::from(elapsed))
            .ok_or(ForgeError::ArithmeticOverflow)?;
        soroban_forge_shared_utils::math::mul_div_floor(
            schedule.total_amount,
            i128::from(elapsed),
            i128::from(period),
        )
    }

    /// Claimable amount belonging to a beneficiary for one linear schedule.
    fn linear_claimable_for(
        env: &Env,
        schedule_id: u64,
        schedule: &VestingSchedule,
        beneficiary: &Address,
        now: u64,
    ) -> Result<i128, ForgeError> {
        let former_balance = Self::load_former_claim(env, schedule_id, beneficiary);
        let current_accrual = if beneficiary == &schedule.beneficiary {
            Self::current_beneficiary_accrual(schedule, now)?
        } else {
            0
        };
        former_balance
            .checked_add(current_accrual)
            .ok_or(ForgeError::ArithmeticOverflow)
    }

    /// Current assignment's vested-but-unclaimed accrual, excluding anything
    /// vested before that assignment began.
    fn current_beneficiary_accrual(
        schedule: &VestingSchedule,
        now: u64,
    ) -> Result<i128, ForgeError> {
        Self::vested_amount(schedule, now)?
            .checked_sub(schedule.reassignment_vested)
            .and_then(|amount| amount.checked_sub(schedule.beneficiary_claimed))
            .ok_or(ForgeError::ArithmeticOverflow)
    }

    /// Seconds elapsed since `start`, saturating at zero.
    ///
    /// Tranche progress is compared on this offset instead of on
    /// `start + unlock_at`, which keeps a `u64::MAX` offset from overflowing:
    /// the tranche is simply never reached. A ledger timestamp before `start`
    /// yields `0`, i.e. nothing unlocked — the conservative direction.
    fn elapsed_since(start: u64, now: u64) -> u64 {
        now.saturating_sub(start)
    }

    /// Derive the lifecycle status of a tranche schedule.
    ///
    /// Same two inputs as the linear kind — ledger time and claimed amount —
    /// with the first unlock standing in for the cliff: `Locked` before it,
    /// `Vesting` from it until the final amount is claimed, `Completed` once
    /// `claimed == total_amount`. `Revoked` overrides both: a frozen schedule
    /// stays `Revoked` even while its frozen remainder is unclaimed or after
    /// it is drained.
    fn tranche_status(schedule: &TrancheSchedule, now: u64) -> Result<VestingStatus, ForgeError> {
        if schedule.revoked_unlocked.is_some() {
            return Ok(VestingStatus::Revoked);
        }
        if schedule.claimed >= schedule.total_amount {
            return Ok(VestingStatus::Completed);
        }
        // Creation rejects an empty table, so the first tranche is always
        // there; the arm is defensive only.
        let Some(first) = schedule.tranches.get(0) else {
            return Ok(VestingStatus::Locked);
        };
        if Self::elapsed_since(schedule.start, now) < first.unlock_at {
            return Ok(VestingStatus::Locked);
        }
        Ok(VestingStatus::Vesting)
    }

    /// Unlocked amount of a tranche schedule at ledger time `now`: the sum of
    /// every tranche whose offset has elapsed.
    ///
    /// The scan stops at the first tranche that has not unlocked yet, which is
    /// exact because creation guarantees strictly increasing offsets (and
    /// bounded because the table is capped at [`MAX_TRANCHES`]). The
    /// cumulative sum is checked even though creation already proved it fits
    /// in `i128`, so a tampered record fails loudly instead of wrapping.
    fn tranche_unlocked(schedule: &TrancheSchedule, now: u64) -> Result<i128, ForgeError> {
        let elapsed = Self::elapsed_since(schedule.start, now);
        let mut total: i128 = 0;
        for tranche in schedule.tranches.iter() {
            if tranche.unlock_at > elapsed {
                break;
            }
            total = total
                .checked_add(tranche.amount)
                .ok_or(ForgeError::ArithmeticOverflow)?;
        }
        Ok(total)
    }

    /// Claimable amount of a tranche schedule at ledger time `now` (unlocked
    /// minus claimed).
    ///
    /// On a `Revoked` tranche schedule the unlocked amount is capped at the
    /// frozen `revoked_unlocked` value: the beneficiary can claim only the
    /// portion that had unlocked at the revocation timestamp, and `0` once
    /// that is fully claimed. Nothing unlocks after revocation.
    fn tranche_claimable(schedule: &TrancheSchedule, now: u64) -> Result<i128, ForgeError> {
        let unlocked = match schedule.revoked_unlocked {
            Some(frozen) => frozen,
            None => Self::tranche_unlocked(schedule, now)?,
        };
        // `unlocked` is monotonic in `now` and `claimed` only ever rises to a
        // previously unlocked value, so the subtraction cannot underflow; use
        // checked arithmetic to fail loudly if the invariant is ever broken.
        unlocked
            .checked_sub(schedule.claimed)
            .filter(|amount| *amount >= 0)
            .ok_or(ForgeError::ArithmeticOverflow)
    }
}

/// Events emitted when a linear schedule is reassigned (to both
/// beneficiaries) or when a revoked schedule's unvested remainder is refunded.
pub mod events {
    use soroban_sdk::{contractevent, Address, Env};

    #[contractevent]
    pub struct BeneficiaryReassignedFrom {
        #[topic]
        pub schedule_id: u64,
        #[topic]
        pub beneficiary: Address,
        pub new_beneficiary: Address,
        pub vested_unclaimed: i128,
        pub reassignment_count: u32,
    }

    #[contractevent]
    pub struct BeneficiaryReassignedTo {
        #[topic]
        pub schedule_id: u64,
        #[topic]
        pub beneficiary: Address,
        pub old_beneficiary: Address,
        pub vested_unclaimed: i128,
        pub reassignment_count: u32,
    }

    /// The unvested remainder of a revoked schedule was returned to its
    /// funder.
    #[contractevent]
    pub struct RevokedRefunded {
        #[topic]
        pub schedule_id: u64,
        #[topic]
        pub funder: Address,
        pub amount: i128,
    }

    pub fn revoked_refunded(env: &Env, schedule_id: u64, funder: &Address, amount: i128) {
        RevokedRefunded {
            schedule_id,
            funder: funder.clone(),
            amount,
        }
        .publish(env);
    }

    #[contractevent]
    pub struct ScheduleCreated {
        #[topic]
        pub schedule_id: u64,
        pub beneficiary: Address,
        pub total_amount: i128,
        pub cliff: u64,
        pub duration: u64,
    }

    pub fn schedule_created(
        env: &Env,
        schedule_id: u64,
        beneficiary: &Address,
        total_amount: i128,
        cliff: u64,
        duration: u64,
    ) {
        ScheduleCreated {
            schedule_id,
            beneficiary: beneficiary.clone(),
            total_amount,
            cliff,
            duration,
        }
        .publish(env);
    }

    pub fn beneficiary_reassigned(
        env: &Env,
        schedule_id: u64,
        old_beneficiary: &Address,
        new_beneficiary: &Address,
        vested_unclaimed: i128,
        reassignment_count: u32,
    ) {
        BeneficiaryReassignedFrom {
            schedule_id,
            beneficiary: old_beneficiary.clone(),
            new_beneficiary: new_beneficiary.clone(),
            vested_unclaimed,
            reassignment_count,
        }
        .publish(env);
        BeneficiaryReassignedTo {
            schedule_id,
            beneficiary: new_beneficiary.clone(),
            old_beneficiary: old_beneficiary.clone(),
            vested_unclaimed,
            reassignment_count,
        }
        .publish(env);
    }

    #[contractevent]
    pub struct ReassignmentProposed {
        #[topic]
        pub schedule_id: u64,
        #[topic]
        pub funder: Address,
        pub current_beneficiary: Address,
        pub pending_beneficiary: Address,
    }

    pub fn reassignment_proposed(
        env: &Env,
        schedule_id: u64,
        funder: &Address,
        current_beneficiary: &Address,
        pending_beneficiary: &Address,
    ) {
        ReassignmentProposed {
            schedule_id,
            funder: funder.clone(),
            current_beneficiary: current_beneficiary.clone(),
            pending_beneficiary: pending_beneficiary.clone(),
        }
        .publish(env);
    }

    #[contractevent]
    pub struct ReassignmentCancelled {
        #[topic]
        pub schedule_id: u64,
        #[topic]
        pub funder: Address,
        pub pending_beneficiary: Address,
    }

    pub fn reassignment_cancelled(
        env: &Env,
        schedule_id: u64,
        funder: &Address,
        pending_beneficiary: &Address,
    ) {
        ReassignmentCancelled {
            schedule_id,
            funder: funder.clone(),
            pending_beneficiary: pending_beneficiary.clone(),
        }
        .publish(env);
    }

    /// A tranche schedule was revoked: the locked remainder was refunded to
    /// the funder, and any tranches already unlocked remain claimable by the
    /// beneficiary.
    #[contractevent]
    pub struct TrancheRevoked {
        #[topic]
        pub schedule_id: u64,
        #[topic]
        pub funder: Address,
        /// Cumulative amount unlocked at the revocation timestamp.
        pub unlocked_at_revocation: i128,
        /// Locked remainder refunded to the funder.
        pub refunded_to_funder: i128,
    }

    pub fn tranche_revoked(
        env: &Env,
        schedule_id: u64,
        funder: &Address,
        unlocked_at_revocation: i128,
        refunded_to_funder: i128,
    ) {
        TrancheRevoked {
            schedule_id,
            funder: funder.clone(),
            unlocked_at_revocation,
            refunded_to_funder,
        }
        .publish(env);
    }

    /// A cliffed-tranche vesting schedule was created.
    #[contractevent]
    pub struct TrancheVestingCreated {
        #[topic]
        pub schedule_id: u64,
        #[topic]
        pub beneficiary: Address,
        pub total_amount: i128,
        pub tranche_count: u32,
    }

    pub fn tranche_vesting_created(
        env: &Env,
        schedule_id: u64,
        beneficiary: &Address,
        total_amount: i128,
        tranche_count: u32,
    ) {
        TrancheVestingCreated {
            schedule_id,
            beneficiary: beneficiary.clone(),
            total_amount,
            tranche_count,
        }
        .publish(env);
    }

    /// One cliffed tranche (or one tranche's share of an aggregate claim)
    /// paid a non-zero amount to the beneficiary.
    #[contractevent]
    pub struct TrancheClaimed {
        #[topic]
        pub schedule_id: u64,
        #[topic]
        pub tranche_index: u32,
        pub beneficiary: Address,
        pub amount: i128,
    }

    pub fn tranche_claimed(
        env: &Env,
        schedule_id: u64,
        tranche_index: u32,
        beneficiary: &Address,
        amount: i128,
    ) {
        TrancheClaimed {
            schedule_id,
            tranche_index,
            beneficiary: beneficiary.clone(),
            amount,
        }
        .publish(env);
    }
}

/// Move `amount` of `token` from this contract to `to`.
///
/// Token failures are bucketed into [`ForgeError::TokenTransferFailed`]
/// rather than forwarded — the same policy as escrow: a client receiving
/// `Error(Contract, #N)` cannot know whether `N` came from the token or this
/// contract, and the root cause remains visible in the transaction's
/// diagnostic events.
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
        // Token returned a typed error (insufficient balance, custom token
        // logic) or the host aborted (most commonly an undeployed token
        // address). The raw discriminant is intentionally discarded.
        _ => Err(ForgeError::TokenTransferFailed),
    }
}

mod storage;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod resource_report;

#[cfg(test)]
mod authz;

#[cfg(test)]
mod props;

#[cfg(test)]
mod tranche_revoke_props;

#[cfg(test)]
mod indexer_fixtures;

#[cfg(test)]
mod model_check;

#[cfg(test)]
mod index_props;

#[cfg(test)]
mod schedule_conservation;
