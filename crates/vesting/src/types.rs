//! Cliffed tranche schedule types (issue #1005).
//!
//! Distinct from the discrete-unlock [`crate::Tranche`] table: each
//! [`VestingTranche`] vests its own amount linearly from its own cliff over
//! its own duration, measured from the shared schedule start.

use soroban_sdk::{contracttype, Address, Vec};

use crate::VestingStatus;

/// One independently vested tranche: `amount` ramps linearly from `cliff`
/// to `duration`, both offsets in seconds from the schedule start.
///
/// `duration > 0` and `cliff <= duration`; `cliff == duration` vests the whole
/// amount at once at the cliff. Different tranches may overlap or have
/// unrelated cliffs and durations.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VestingTranche {
    /// Total amount belonging to this tranche; must be positive.
    pub amount: i128,
    /// Seconds after the schedule start at which this tranche begins vesting.
    pub cliff: u64,
    /// Seconds after the schedule start at which this tranche is fully vested.
    pub duration: u64,
}

/// A vesting schedule made of independent cliff-plus-ramp tranches.
///
/// Shares the monotonic id space with the linear and discrete-tranche
/// schedules under its own persistent key. `tranche_claimed[i]` tracks what
/// has been paid out of `tranches[i]`, so per-tranche and aggregate claims
/// reconcile exactly.
#[contracttype]
#[derive(Clone, Debug)]
pub struct TrancheVestingSchedule {
    /// Party that funded the grant.
    pub funder: Address,
    /// Current recipient of vested tokens.
    pub beneficiary: Address,
    /// Token contract whose balance is drawn down.
    pub token: Address,
    /// Sum of every tranche amount.
    pub total_amount: i128,
    /// Ledger timestamp the tranche cliffs and durations are measured from.
    pub start: u64,
    /// Immutable per-tranche schedules, in creation order.
    pub tranches: Vec<VestingTranche>,
    /// Cumulative amount already claimed from each tranche, indexed alike.
    pub tranche_claimed: Vec<i128>,
    /// Total amount already paid across all tranches.
    pub claimed: i128,
    /// Vested amount frozen at revocation (`None`; revocation remains linear
    /// and discrete-tranche only).
    pub revoked_vested: Option<i128>,
    /// Current lifecycle state.
    pub status: VestingStatus,
}
