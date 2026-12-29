//! Property tests for metered subscription settlement.
//!
//! These properties exercise the complete path from a randomized quota and
//! usage record through `quote_period` and the real SEP-41 `charge` call. The
//! pure arithmetic tests in `metering.rs` are useful, but they do not prove
//! that the amount used by settlement is the amount exposed by the quote or
//! that a failed payment leaves the meter retryable.

use crate::{
    period_amount, MetricQuota, SorobanForgeSubscriptionPaymentsClient, SubscriptionPayments,
    SubscriptionStatus, UsageRecord,
};
use proptest::prelude::*;
use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::token::{Client as TokenClient, StellarAssetClient};
use soroban_sdk::{Address, Env, Symbol, Vec};

const START: u64 = 1_000_000;
const PERIOD: u64 = 100;
const METRIC: &str = "requests";

#[derive(Clone, Debug)]
struct MeterCase {
    base: i128,
    included: u64,
    price: i128,
    bucket: u64,
    cap: Option<u64>,
    units: u64,
}

fn quota(env: &Env, case: &MeterCase) -> MetricQuota {
    MetricQuota {
        metric: Symbol::new(env, METRIC),
        included_units: case.included,
        overage_price: case.price,
        bucket_units: case.bucket,
        max_overage_units: case.cap,
    }
}

fn quota_vec(env: &Env, case: &MeterCase) -> Vec<MetricQuota> {
    Vec::from_slice(env, &[quota(env, case)])
}

fn setup(case: &MeterCase, mint: i128) -> (Env, Address, Address, Address, Address, u64) {
    let env = Env::default();
    env.mock_all_auths_allowing_non_root_auth();
    env.ledger().set_timestamp(START);

    let admin = Address::generate(&env);
    let token = env.register_stellar_asset_contract_v2(admin).address();
    let subscriber = Address::generate(&env);
    let provider = Address::generate(&env);
    StellarAssetClient::new(&env, &token).mint(&subscriber, &mint);

    let contract = env.register(SubscriptionPayments, (&Address::generate(&env),));
    crate::approve_pulls(&env, &token, &subscriber, &contract);
    let client = SorobanForgeSubscriptionPaymentsClient::new(&env, &contract);
    let id = client.subscribe(&subscriber, &provider, &token, &case.base, &PERIOD);
    client.set_quotas(&id, &quota_vec(&env, case));
    // `record_usage` rejects zero units, so an idle period records nothing.
    if case.units > 0 {
        client.record_usage(&id, &Symbol::new(&env, METRIC), &case.units);
    }

    (env, token, subscriber, provider, contract, id)
}

fn expected_quote(case: &MeterCase) -> i128 {
    let overage = case.units.saturating_sub(case.included);
    let billable = case.cap.map_or(overage, |cap| overage.min(cap));
    let buckets = billable.div_ceil(case.bucket);
    case.base + case.price * i128::from(buckets)
}

fn cases() -> impl Strategy<Value = MeterCase> {
    (
        1i128..=1_000,
        0u64..=500,
        1i128..=50,
        1u64..=50,
        prop::option::of(0u64..=500),
        prop_oneof![1 => Just(0u64), 9 => 1u64..=2_000],
    )
        .prop_map(|(base, included, price, bucket, cap, units)| MeterCase {
            base,
            included,
            price,
            bucket,
            cap,
            units,
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn prop_quote_and_charge_use_the_same_metered_amount(case in cases()) {
        let expected = expected_quote(&case);
        let (env, token, subscriber, provider, contract, id) = setup(&case, expected + 1_000);
        // `period_amount` is the arithmetic oracle used by the contract. Keep
        // the pure result in this assertion as well as the client-level quote.
        let records = Vec::from_slice(
            &env,
            &[UsageRecord {
                subscription_id: id,
                metric: Symbol::new(&env, METRIC),
                units: case.units,
                period_start: START,
            }],
        );
        prop_assert_eq!(period_amount(case.base, &quota_vec(&env, &case), &records), Ok(expected));

        let client = SorobanForgeSubscriptionPaymentsClient::new(&env, &contract);
        prop_assert_eq!(client.quote_period(&id), expected);

        env.ledger().set_timestamp(START + PERIOD);
        let provider_before = TokenClient::new(&env, &token).balance(&provider);
        prop_assert_eq!(client.charge(&id), expected);
        prop_assert_eq!(
            TokenClient::new(&env, &token).balance(&provider) - provider_before,
            expected
        );
        prop_assert_eq!(TokenClient::new(&env, &token).balance(&subscriber), 1_000);
        prop_assert_eq!(client.get_subscription(&id).last_charged, START + PERIOD);
        prop_assert_eq!(client.get_usage(&id, &Symbol::new(&env, METRIC)).units, 0);
    }

    #[test]
    fn prop_failed_metered_payment_preserves_the_retry_amount(case in cases()) {
        let expected = expected_quote(&case);
        let (env, token, subscriber, provider, contract, id) = setup(&case, 0);
        let client = SorobanForgeSubscriptionPaymentsClient::new(&env, &contract);
        let metric = Symbol::new(&env, METRIC);
        let before = client.get_usage(&id, &metric);
        let provider_before = TokenClient::new(&env, &token).balance(&provider);

        env.ledger().set_timestamp(START + PERIOD);
        prop_assert_eq!(client.quote_period(&id), expected);
        prop_assert_eq!(client.charge(&id), 0);
        prop_assert_eq!(TokenClient::new(&env, &token).balance(&provider), provider_before);
        prop_assert_eq!(client.get_subscription(&id).status, SubscriptionStatus::PastDue);
        prop_assert_eq!(client.get_usage(&id, &metric), before);
        prop_assert_eq!(client.quote_period(&id), expected);

        // Funding the subscriber after the failed attempt must make the retry
        // settle exactly the same metered amount; the usage record is not
        // allowed to disappear or be repriced on the failed attempt.
        StellarAssetClient::new(&env, &token).mint(&subscriber, &expected);
        prop_assert_eq!(client.charge(&id), expected);
        prop_assert_eq!(TokenClient::new(&env, &token).balance(&provider), expected);
        prop_assert_eq!(client.get_usage(&id, &metric).units, 0);
        prop_assert_eq!(client.get_subscription(&id).status, SubscriptionStatus::Active);
    }
}
