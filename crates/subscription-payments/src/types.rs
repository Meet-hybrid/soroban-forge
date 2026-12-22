use soroban_sdk::{contracttype, Address, Vec};

use crate::MetricQuota;

/// A provider-published tier that can be copied into subscriber agreements.
///
/// Subscriptions snapshot these terms when they join or switch tiers, so
/// editing or cancelling a catalog offer never retroactively changes an
/// existing subscription.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Plan {
    pub plan_id: u64,
    pub provider: Address,
    pub token: Address,
    pub amount: i128,
    pub period: u64,
    pub quotas: Vec<MetricQuota>,
    /// False after the provider withdraws the plan from new subscriptions.
    pub active: bool,
}
