//! Property and parity tests for the read-only batch quote, `quote_sales`.
//!
//! Verified invariants:
//! 1. Payout parity: for randomized split configurations, optional price
//!    tiers, and batches, the per-sale quotes and the totals returned by
//!    `quote_sales` equal what `settle_sales` returns, moves between real
//!    token balances, and commits to the settlement summary.
//! 2. Quote consistency: each entry of the batch quote equals the
//!    single-sale `quote_sale` for the same amount.
//! 3. Error parity: `quote_sales` fails with the same error as `settle_sales`
//!    for an unregistered collection, an empty or oversized batch, a
//!    non-positive amount, and an arithmetic overflow.
//! 4. Read-only: `quote_sales` needs no authorization and emits no events,
//!    writes no settlement state, and leaves every entry's TTL untouched.

use crate::{
    BatchQuote, DataKey, MarketplaceRoyalties, RoyaltyShare, SettlementSummary,
    SorobanForgeMarketplaceRoyaltiesClient, MAX_SETTLE_SALES,
};
use proptest::collection::vec as prop_vec;
use proptest::prelude::*;
use proptest::test_runner::RngSeed;
use soroban_forge_shared_utils::ForgeError;
use soroban_forge_test_utils::{advance_ledger, entry_ttl};
use soroban_sdk::testutils::{Address as _, Events as _};
use soroban_sdk::token::{Client as TokenClient, StellarAssetClient};
use soroban_sdk::{Address, Env};
use std::vec::Vec;

const SELLER_POOL: usize = 4;
const BATCH_CASES: u32 = 64;
/// Bounded below `MAX_SETTLE_SALES` so up to three recipients per sale stay
/// within Soroban's default per-invocation host budget; the full-size batch
/// is covered by a deterministic single-recipient test.
const MAX_PROP_BATCH_SALES: usize = 6;
const MAX_PROP_TIERS: usize = 4;

/// A labelled invalid batch (as seller index and amount pairs) and the error
/// both entrypoints must return for it.
type ErrorCase = (&'static str, Vec<(usize, i128)>, ForgeError);

struct World {
    env: Env,
    token: Address,
    contract_id: Address,
    collection: Address,
    payer: Address,
    sellers: Vec<Address>,
    recipients: Vec<Address>,
}

/// Register a collection with `weights` as its split, optional `tiers`, and
/// `mint_amount` tokens in the payer's balance.
fn setup_world(weights: &[u32], tiers: &[(i128, u32)], mint_amount: i128) -> World {
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let token = env.register_stellar_asset_contract_v2(admin).address();
    let collection = Address::generate(&env);
    let payer = Address::generate(&env);
    let sellers: Vec<Address> = (0..SELLER_POOL).map(|_| Address::generate(&env)).collect();
    let recipients: Vec<Address> = weights.iter().map(|_| Address::generate(&env)).collect();
    if mint_amount > 0 {
        StellarAssetClient::new(&env, &token).mint(&payer, &mint_amount);
    }

    let contract_id = env.register(MarketplaceRoyalties, (&Address::generate(&env),));
    let client = SorobanForgeMarketplaceRoyaltiesClient::new(&env, &contract_id);

    let mut shares = soroban_sdk::Vec::new(&env);
    for (recipient, &bps) in recipients.iter().zip(weights) {
        shares.push_back(RoyaltyShare {
            recipient: recipient.clone(),
            bps,
        });
    }
    client.set_royalty_splits(&collection, &shares);

    if !tiers.is_empty() {
        let mut sdk_tiers = soroban_sdk::Vec::new(&env);
        for &(min_amount, bps) in tiers {
            sdk_tiers.push_back((min_amount, bps));
        }
        client.set_royalty_tiers(&collection, &sdk_tiers);
    }

    World {
        env,
        token,
        contract_id,
        collection,
        payer,
        sellers,
        recipients,
    }
}

impl World {
    fn client(&self) -> SorobanForgeMarketplaceRoyaltiesClient<'_> {
        SorobanForgeMarketplaceRoyaltiesClient::new(&self.env, &self.contract_id)
    }

    fn balance(&self, address: &Address) -> i128 {
        TokenClient::new(&self.env, &self.token).balance(address)
    }

    fn sales(&self, plan: &[(usize, i128)]) -> soroban_sdk::Vec<(Address, i128)> {
        let mut sales = soroban_sdk::Vec::new(&self.env);
        for &(seller_idx, amount) in plan {
            sales.push_back((self.sellers[seller_idx % SELLER_POOL].clone(), amount));
        }
        sales
    }
}

/// Zero to `MAX_PROP_TIERS` strictly increasing brackets starting at `1`,
/// with rates low enough to sit under the default 100% cap.
fn tiers_strategy() -> impl Strategy<Value = Vec<(i128, u32)>> {
    let rate = 0_u32..=10_000_u32;
    let gap = prop_oneof![1_i128..=5_i128, 1_i128..=10_000_i128];
    (0usize..=MAX_PROP_TIERS).prop_flat_map(move |count| {
        (
            prop_vec(rate.clone(), count..=count),
            prop_vec(gap.clone(), count..=count),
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

/// One to three recipient weights whose sum stays within 10,000 bps. Zero
/// weights are allowed so the equal-split branch under tiers is exercised.
fn weights_strategy() -> impl Strategy<Value = Vec<u32>> {
    prop_vec(0_u32..=3_333_u32, 1..=3)
}

/// Sale amounts weighted toward bracket-sized and rounding-prone values.
fn amount_strategy() -> impl Strategy<Value = i128> {
    prop_oneof![
        2 => prop_oneof![Just(1_i128), Just(9_999_i128), Just(10_000_i128), Just(10_001_i128)],
        3 => 1_i128..=1_000_i128,
        5 => 1_i128..=1_000_000_000_i128,
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: BATCH_CASES,
        // Fixed seed so CI and local runs reproduce identical batches.
        rng_seed: RngSeed::Fixed(0x4241_5443_4851_5545),
        ..ProptestConfig::default()
    })]

    /// `quote_sales` reports exactly what `settle_sales` pays: per-sale
    /// amounts, effective rates, totals, token balance deltas, and the
    /// committed summary all agree, and the quote itself changes nothing.
    #[test]
    fn prop_batch_quote_matches_settle_sales_payout(
        weights in weights_strategy(),
        tiers in tiers_strategy(),
        picks in prop_vec((0usize..SELLER_POOL, amount_strategy()), 1..=MAX_PROP_BATCH_SALES),
    ) {
        let total: i128 = picks.iter().map(|(_, amount)| *amount).sum();
        let w = setup_world(&weights, &tiers, total);
        let client = w.client();
        let sales = w.sales(&picks);

        let batch: BatchQuote = client.quote_sales(&w.collection, &sales);

        // The quote writes no settlement state.
        prop_assert_eq!(
            client.try_get_settlement_summary(&w.collection),
            Err(Ok(ForgeError::NotFound))
        );

        // Every entry equals the single-sale quote and conserves its amount.
        prop_assert_eq!(batch.quotes.len() as usize, picks.len());
        let mut royalty_sum = 0_i128;
        for (index, &(_, amount)) in picks.iter().enumerate() {
            let quote = batch.quotes.get(index as u32).unwrap();
            prop_assert_eq!(quote.clone(), client.quote_sale(&w.collection, &amount));
            prop_assert_eq!(quote.gross, amount);
            prop_assert_eq!(quote.royalty_amount + quote.seller_net, amount);
            royalty_sum += quote.royalty_amount;
        }
        prop_assert_eq!(batch.gross_total, total);
        prop_assert_eq!(batch.royalty_total, royalty_sum);
        prop_assert_eq!(batch.seller_total, total - royalty_sum);

        // Settling the same batch pays exactly what was quoted.
        let settlements = client.settle_sales(&w.collection, &w.token, &w.payer, &sales);
        prop_assert_eq!(settlements.len(), batch.quotes.len());
        for index in 0..settlements.len() {
            let settled = settlements.get(index).unwrap();
            let quote = batch.quotes.get(index).unwrap();
            prop_assert_eq!(settled.royalty_share, quote.royalty_amount);
            prop_assert_eq!(settled.seller_net, quote.seller_net);
        }

        let seller_gain: i128 = w.sellers.iter().map(|s| w.balance(s)).sum();
        let recipient_gain: i128 = w.recipients.iter().map(|r| w.balance(r)).sum();
        prop_assert_eq!(seller_gain, batch.seller_total);
        prop_assert_eq!(recipient_gain, batch.royalty_total);
        prop_assert_eq!(w.balance(&w.payer), 0);
        prop_assert_eq!(w.balance(&w.contract_id), 0);

        let summary = client.get_settlement_summary(&w.collection);
        prop_assert_eq!(
            summary.clone(),
            SettlementSummary {
                sales: picks.len() as u32,
                gross_volume: batch.gross_total,
                royalties_paid: batch.royalty_total,
            }
        );

        // Quoting again after settlement is stable and still writes nothing.
        let after = client.quote_sales(&w.collection, &sales);
        prop_assert_eq!(after, batch);
        prop_assert_eq!(client.get_settlement_summary(&w.collection), summary);
    }
}

/// The largest accepted batch quotes and settles identically, and one sale
/// more is rejected by both entrypoints with the same error.
#[test]
fn quote_sales_covers_the_full_settle_sales_batch_size() {
    let plan: Vec<(usize, i128)> = (0..MAX_SETTLE_SALES as usize)
        .map(|index| (index, 1_000 + 7 * index as i128))
        .collect();
    let total: i128 = plan.iter().map(|(_, amount)| *amount).sum();
    let w = setup_world(&[500], &[], total);
    let client = w.client();
    let sales = w.sales(&plan);

    let batch = client.quote_sales(&w.collection, &sales);
    assert_eq!(batch.quotes.len(), MAX_SETTLE_SALES);
    assert_eq!(batch.gross_total, total);

    let settlements = client.settle_sales(&w.collection, &w.token, &w.payer, &sales);
    let settled_royalty: i128 = settlements.iter().map(|s| s.royalty_share).sum();
    assert_eq!(settled_royalty, batch.royalty_total);
    assert_eq!(
        client.get_settlement_summary(&w.collection).royalties_paid,
        batch.royalty_total
    );

    let mut oversized = plan.clone();
    oversized.push((0, 1_000));
    let too_many = w.sales(&oversized);
    assert_eq!(
        client.try_quote_sales(&w.collection, &too_many),
        Err(Ok(ForgeError::InvalidInput))
    );
    assert_eq!(
        client.try_settle_sales(&w.collection, &w.token, &w.payer, &too_many),
        Err(Ok(ForgeError::InvalidInput))
    );
}

/// `quote_sales` fails with exactly the error `settle_sales` returns for the
/// same arguments, for every validation and arithmetic failure.
#[test]
fn quote_sales_fails_with_the_same_errors_as_settle_sales() {
    let w = setup_world(&[500], &[], 1_000_000);
    let client = w.client();

    let cases: Vec<ErrorCase> = std::vec![
        ("empty batch", std::vec![], ForgeError::InvalidInput),
        (
            "zero amount",
            std::vec![(0, 1_000), (1, 0)],
            ForgeError::InvalidInput,
        ),
        (
            "negative amount",
            std::vec![(0, -1), (1, 1_000)],
            ForgeError::InvalidInput,
        ),
        (
            "gross overflow",
            std::vec![(0, i128::MAX), (1, 1)],
            ForgeError::ArithmeticOverflow,
        ),
    ];
    for (label, plan, expected) in cases {
        let sales = w.sales(&plan);
        assert_eq!(
            client.try_quote_sales(&w.collection, &sales),
            Err(Ok(expected)),
            "quote_sales: {label}"
        );
        assert_eq!(
            client.try_settle_sales(&w.collection, &w.token, &w.payer, &sales),
            Err(Ok(expected)),
            "settle_sales: {label}"
        );
    }

    // Unregistered collection: `NotFound` from both, before any batch check.
    let unknown = Address::generate(&w.env);
    let sales = w.sales(&[(0, 1_000)]);
    assert_eq!(
        client.try_quote_sales(&unknown, &sales),
        Err(Ok(ForgeError::NotFound))
    );
    assert_eq!(
        client.try_settle_sales(&unknown, &w.token, &w.payer, &sales),
        Err(Ok(ForgeError::NotFound))
    );
    let empty = w.sales(&[]);
    assert_eq!(
        client.try_quote_sales(&unknown, &empty),
        Err(Ok(ForgeError::NotFound))
    );
}

/// The aggregate check against the stored summary is part of the quote: a
/// batch that would overflow the committed totals fails the same way.
#[test]
fn quote_sales_fails_when_the_batch_would_overflow_the_summary() {
    let w = setup_world(&[500], &[], i128::MAX);
    let client = w.client();

    // One huge settled sale leaves the summary's gross volume near the limit.
    let huge = i128::MAX - 10;
    client.settle_sale(&w.collection, &w.token, &w.payer, &w.sellers[0], &huge);

    let sales = w.sales(&[(1, 100)]);
    assert_eq!(
        client.try_quote_sales(&w.collection, &sales),
        Err(Ok(ForgeError::ArithmeticOverflow))
    );
    assert_eq!(
        client.try_settle_sales(&w.collection, &w.token, &w.payer, &sales),
        Err(Ok(ForgeError::ArithmeticOverflow))
    );
}

/// With a blank auth envelope the quote still succeeds, emits no events,
/// writes no settlement state, and extends no entry's TTL.
#[test]
fn quote_sales_requires_no_auth_and_writes_nothing() {
    let w = setup_world(&[300, 200], &[(1, 800), (5_000, 400)], 0);
    let client = w.client();
    let sales = w.sales(&[(0, 1_000), (1, 7_500), (2, 3)]);

    // Let the configuration age so an unexpected bump would be visible.
    advance_ledger(&w.env, 100);
    let royalty_key = DataKey::Royalty(w.collection.clone());
    let splits_key = DataKey::Splits(w.collection.clone());
    let tiers_key = DataKey::Tiers(w.collection.clone());
    let ttls_before = (
        entry_ttl(&w.env, &w.contract_id, &royalty_key),
        entry_ttl(&w.env, &w.contract_id, &splits_key),
        entry_ttl(&w.env, &w.contract_id, &tiers_key),
    );

    // Blank envelope: every `require_auth` would abort.
    w.env.set_auths(&[]);
    let batch = client.quote_sales(&w.collection, &sales);
    assert_eq!(batch.quotes.len(), 3);
    assert!(w.env.events().all().events().is_empty());
    assert_eq!(
        client.try_get_settlement_summary(&w.collection),
        Err(Ok(ForgeError::NotFound))
    );
    assert_eq!(
        ttls_before,
        (
            entry_ttl(&w.env, &w.contract_id, &royalty_key),
            entry_ttl(&w.env, &w.contract_id, &splits_key),
            entry_ttl(&w.env, &w.contract_id, &tiers_key),
        )
    );
}
