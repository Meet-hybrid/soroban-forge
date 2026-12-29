//! Property tests that price-bracket tiers, recipient splits, and the
//! collection-wide max royalty cap hold together for every sale amount.
//!
//! The cap, the split, and the tiers are each validated by a separate
//! setter. These tests drive random sequences of those setters against a
//! small acceptance model and then probe sale amounts, including values near
//! `i128::MAX`, so a combination the setters let through cannot pay out more
//! than the cap.
//!
//! Verified invariants:
//! 1. Setter agreement: every cap, split, and tier update is accepted or
//!    rejected exactly as the model predicts, and a rejected update leaves
//!    the stored cap, split, and tiers unchanged.
//! 2. Stored coherence: after every update the stored split total and every
//!    stored tier rate are at most the stored cap.
//! 3. Cap bound: for every probed sale amount the quoted `royalty_bps` is at
//!    most the cap and the quoted royalty never exceeds
//!    `floor(amount * cap / 10_000)`.
//! 4. Quote-settlement agreement: `quote_sale`, `quote_sales`, `settle_sale`,
//!    and `settle_sales` agree on every royalty share and seller net, and the
//!    royalty actually transferred respects the same bound.

use crate::{
    MarketplaceRoyalties, RoyaltyShare, SorobanForgeMarketplaceRoyaltiesClient, MAX_ROYALTY_TIERS,
};
use proptest::collection::vec as prop_vec;
use proptest::prelude::*;
use proptest::test_runner::RngSeed;
use soroban_forge_shared_utils::ForgeError;
use soroban_sdk::testutils::Address as _;
use soroban_sdk::token::{Client as TokenClient, StellarAssetClient};
use soroban_sdk::{Address, Env};
use std::vec::Vec;

const CAP_CASES: u32 = 64;
const MAX_OPS: usize = 8;
const MAX_PROP_TIERS: usize = 4;
const MAX_PROP_SPLITS: usize = 3;
const MAX_SETTLE_AMOUNTS: usize = 3;
/// Settled amounts are bounded so that funding both a `settle_sale` pass and
/// a `settle_sales` pass can never overflow the token's `i128` supply.
const MAX_SETTLE_AMOUNT: i128 = i128::MAX / 16;

/// One attempted configuration change.
#[derive(Clone, Debug)]
enum ConfigOp {
    SetCap(u32),
    SetSplits(Vec<u32>),
    SetTiers(Vec<(i128, u32)>),
    ClearTiers,
}

/// What the contract is expected to hold after the accepted updates.
struct Model {
    cap: u32,
    split_total: u32,
    tiers: Vec<(i128, u32)>,
}

impl Model {
    fn max_tier_bps(&self) -> u32 {
        self.tiers.iter().map(|&(_, bps)| bps).max().unwrap_or(0)
    }

    /// Whether the contract should accept `op`, per the documented rules.
    fn accepts(&self, op: &ConfigOp) -> bool {
        match op {
            ConfigOp::SetCap(cap) => {
                *cap <= 10_000 && self.split_total <= *cap && self.max_tier_bps() <= *cap
            }
            ConfigOp::SetSplits(weights) => {
                let total: u32 = weights.iter().sum();
                total <= 10_000 && total <= self.cap
            }
            ConfigOp::SetTiers(tiers) => tiers.iter().all(|&(_, bps)| bps <= self.cap),
            ConfigOp::ClearTiers => true,
        }
    }

    fn apply(&mut self, op: &ConfigOp) {
        match op {
            ConfigOp::SetCap(cap) => self.cap = *cap,
            ConfigOp::SetSplits(weights) => self.split_total = weights.iter().sum(),
            ConfigOp::SetTiers(tiers) => self.tiers = tiers.clone(),
            ConfigOp::ClearTiers => self.tiers.clear(),
        }
    }
}

/// Independent oracle for the most a sale of `amount` may pay in royalties
/// under a `cap` in basis points: `floor(amount * cap / 10_000)`, computed
/// without overflowing `i128`.
fn cap_ceiling(amount: i128, cap: u32) -> i128 {
    (amount / 10_000) * i128::from(cap) + ((amount % 10_000) * i128::from(cap)) / 10_000
}

fn cap_strategy() -> impl Strategy<Value = u32> {
    prop_oneof![
        2 => Just(10_000_u32),
        3 => 0_u32..=10_000_u32,
        3 => 0_u32..=1_000_u32,
    ]
}

fn rate_strategy() -> impl Strategy<Value = u32> {
    prop_oneof![
        1 => Just(0_u32),
        3 => 0_u32..=10_000_u32,
        4 => 0_u32..=1_000_u32,
    ]
}

/// A valid table: strictly increasing minimums starting at `1`.
fn tier_table_strategy() -> impl Strategy<Value = Vec<(i128, u32)>> {
    (1usize..=MAX_PROP_TIERS).prop_flat_map(|count| {
        (
            prop_vec(rate_strategy(), count..=count),
            prop_vec(
                prop_oneof![1_i128..=5_i128, 1_i128..=100_000_i128],
                count..=count,
            ),
        )
            .prop_map(|(rates, gaps)| {
                let mut table = Vec::with_capacity(rates.len());
                let mut min_amount = 1_i128;
                for (index, (rate, step)) in rates.into_iter().zip(gaps).enumerate() {
                    if index > 0 {
                        min_amount += step;
                    }
                    table.push((min_amount, rate));
                }
                table
            })
    })
}

fn op_strategy() -> impl Strategy<Value = ConfigOp> {
    prop_oneof![
        3 => cap_strategy().prop_map(ConfigOp::SetCap),
        3 => prop_vec(0_u32..=3_333_u32, 1..=MAX_PROP_SPLITS).prop_map(ConfigOp::SetSplits),
        3 => tier_table_strategy().prop_map(ConfigOp::SetTiers),
        1 => Just(ConfigOp::ClearTiers),
    ]
}

fn settle_amount_strategy() -> impl Strategy<Value = i128> {
    prop_oneof![
        3 => 1_i128..=100_000_i128,
        2 => 1_i128..=1_000_000_000_000_i128,
        1 => (MAX_SETTLE_AMOUNT - 1_000_000)..=MAX_SETTLE_AMOUNT,
    ]
}

/// Quote-only amounts reach the top of the `i128` range, where an unchecked
/// intermediate product would overflow.
fn probe_amount_strategy() -> impl Strategy<Value = i128> {
    prop_oneof![
        3 => 1_i128..=20_000_i128,
        2 => 1_i128..=1_000_000_000_i128,
        2 => (i128::MAX - 1_000_000)..=i128::MAX,
        1 => 1_i128..=i128::MAX,
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: CAP_CASES,
        // Fixed seed so CI and local runs reproduce identical sequences.
        rng_seed: RngSeed::Fixed(0x4341_5050_524f_5053),
        ..ProptestConfig::default()
    })]

    /// Whatever sequence of cap, split, and tier updates the setters accept,
    /// no sale amount is quoted or settled above the cap, and quote and
    /// settlement agree.
    #[test]
    fn prop_royalty_never_exceeds_cap_and_quote_matches_settlement(
        ops in prop_vec(op_strategy(), 1..=MAX_OPS),
        probes in prop_vec(probe_amount_strategy(), 1..=6),
        settle_amounts in prop_vec(settle_amount_strategy(), 1..=MAX_SETTLE_AMOUNTS),
    ) {
        let env = Env::default();
        env.mock_all_auths();
        let admin = Address::generate(&env);
        let token = env.register_stellar_asset_contract_v2(admin).address();
        let collection = Address::generate(&env);
        let payer = Address::generate(&env);
        let seller = Address::generate(&env);
        let recipients: Vec<Address> =
            (0..MAX_PROP_SPLITS).map(|_| Address::generate(&env)).collect();
        let settle_total: i128 = settle_amounts.iter().sum();
        StellarAssetClient::new(&env, &token).mint(&payer, &(settle_total * 2));
        let token_client = TokenClient::new(&env, &token);

        let contract_id = env.register(MarketplaceRoyalties, (&Address::generate(&env),));
        let client = SorobanForgeMarketplaceRoyaltiesClient::new(&env, &contract_id);

        client.set_royalty_splits(
            &collection,
            &soroban_sdk::vec![
                &env,
                RoyaltyShare { recipient: recipients[0].clone(), bps: 500 },
            ],
        );
        let mut model = Model { cap: 10_000, split_total: 500, tiers: Vec::new() };

        for op in &ops {
            let expected_ok = model.accepts(op);
            let result = match op {
                ConfigOp::SetCap(cap) => client.try_set_max_royalty_cap(&collection, cap),
                ConfigOp::SetSplits(weights) => {
                    let mut shares = soroban_sdk::Vec::new(&env);
                    for (recipient, &bps) in recipients.iter().zip(weights) {
                        shares.push_back(RoyaltyShare { recipient: recipient.clone(), bps });
                    }
                    client.try_set_royalty_splits(&collection, &shares)
                }
                ConfigOp::SetTiers(tiers) => {
                    prop_assert!(tiers.len() <= MAX_ROYALTY_TIERS as usize);
                    let mut sdk_tiers = soroban_sdk::Vec::new(&env);
                    for &(min_amount, bps) in tiers {
                        sdk_tiers.push_back((min_amount, bps));
                    }
                    client.try_set_royalty_tiers(&collection, &sdk_tiers)
                }
                ConfigOp::ClearTiers => client.try_clear_royalty_tiers(&collection),
            };
            if expected_ok {
                prop_assert_eq!(result, Ok(Ok(())), "expected {:?} to be accepted", op);
                model.apply(op);
            } else {
                prop_assert_eq!(
                    result,
                    Err(Ok(ForgeError::InvalidInput)),
                    "expected {:?} to be rejected",
                    op
                );
            }

            // The stored cap, split, and tiers match the model, and the
            // stored split and tiers sit inside the stored cap.
            let cap = client.get_max_royalty_cap(&collection);
            prop_assert_eq!(cap, model.cap);
            let split_total: u32 = client
                .get_royalty_splits(&collection)
                .iter()
                .map(|share| share.bps)
                .sum();
            prop_assert_eq!(split_total, model.split_total);
            prop_assert!(split_total <= cap);
            let stored_tiers: Vec<(i128, u32)> =
                client.get_royalty_tiers(&collection).iter().collect();
            prop_assert_eq!(&stored_tiers, &model.tiers);
            prop_assert!(stored_tiers.iter().all(|&(_, bps)| bps <= cap));
        }

        // Cap bound on every probed amount, up to the top of the i128 range.
        let cap = model.cap;
        for &amount in probes.iter().chain(settle_amounts.iter()) {
            let quote = client.quote_sale(&collection, &amount);
            prop_assert!(quote.royalty_bps <= cap, "bps {} above cap {}", quote.royalty_bps, cap);
            prop_assert!(
                quote.royalty_amount <= cap_ceiling(amount, cap),
                "royalty {} above cap ceiling for amount {} at cap {}",
                quote.royalty_amount, amount, cap
            );
            prop_assert!(quote.royalty_amount >= 0);
            prop_assert_eq!(quote.royalty_amount + quote.seller_net, amount);
        }

        // Settlement agrees with the quote, one sale at a time.
        let mut royalty_paid = 0_i128;
        for &amount in &settle_amounts {
            let quote = client.quote_sale(&collection, &amount);
            let before: i128 = recipients.iter().map(|r| token_client.balance(r)).sum();
            let settled = client.settle_sale(&collection, &token, &payer, &seller, &amount);
            prop_assert_eq!(settled.royalty_share, quote.royalty_amount);
            prop_assert_eq!(settled.seller_net, quote.seller_net);
            let after: i128 = recipients.iter().map(|r| token_client.balance(r)).sum();
            prop_assert_eq!(after - before, quote.royalty_amount);
            prop_assert!(after - before <= cap_ceiling(amount, cap));
            royalty_paid += quote.royalty_amount;
        }

        // And as one batch, against the batch quote.
        let mut sales = soroban_sdk::Vec::new(&env);
        for &amount in &settle_amounts {
            sales.push_back((seller.clone(), amount));
        }
        let batch = client.quote_sales(&collection, &sales);
        let settlements = client.settle_sales(&collection, &token, &payer, &sales);
        prop_assert_eq!(settlements.len(), batch.quotes.len());
        for index in 0..settlements.len() {
            let settled = settlements.get(index).unwrap();
            let quote = batch.quotes.get(index).unwrap();
            prop_assert_eq!(settled.royalty_share, quote.royalty_amount);
            prop_assert_eq!(settled.seller_net, quote.seller_net);
            prop_assert!(quote.royalty_bps <= cap);
        }
        prop_assert!(batch.royalty_total <= cap_ceiling(settle_total, cap));
        royalty_paid += batch.royalty_total;

        let summary = client.get_settlement_summary(&collection);
        prop_assert_eq!(summary.royalties_paid, royalty_paid);
        prop_assert_eq!(summary.gross_volume, settle_total * 2);
        prop_assert_eq!(token_client.balance(&contract_id), 0);
    }
}
