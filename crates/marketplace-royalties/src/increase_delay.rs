//! Tests for the royalty-increase delay (issue #868).
//!
//! A collection that raises its royalty must not be able to do so right
//! before a large sale: increases are scheduled and take effect after a
//! configurable delay, while decreases apply at once.

use crate::{
    MarketplaceRoyalties, RoyaltyShare, RoyaltyStatus, SorobanForgeMarketplaceRoyaltiesClient,
    MAX_ROYALTY_INCREASE_DELAY,
};
use soroban_forge_shared_utils::ForgeError;
use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::token::{Client as TokenClient, StellarAssetClient};
use soroban_sdk::{vec, Address, Env};

const START: u64 = 1_000_000;
const DELAY: u64 = 3_600;
const SALE: i128 = 10_000;

struct Fixture<'a> {
    env: Env,
    client: SorobanForgeMarketplaceRoyaltiesClient<'a>,
    token: TokenClient<'a>,
    collection: Address,
    recipient: Address,
    seller: Address,
    payer: Address,
}

/// Collection registered at 500 bps with a one-hour increase delay.
fn fixture<'a>() -> Fixture<'a> {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().with_mut(|l| l.timestamp = START);

    let admin = Address::generate(&env);
    let sac = env.register_stellar_asset_contract_v2(admin);
    let token_address = sac.address();
    let payer = Address::generate(&env);
    StellarAssetClient::new(&env, &token_address).mint(&payer, &1_000_000_i128);

    let contract_id = env.register(MarketplaceRoyalties, (&Address::generate(&env),));
    let client = SorobanForgeMarketplaceRoyaltiesClient::new(&env, &contract_id);
    let collection = Address::generate(&env);
    let recipient = Address::generate(&env);
    client.set_royalty(&collection, &recipient, &500_u32);
    client.set_royalty_increase_delay(&collection, &DELAY);

    Fixture {
        token: TokenClient::new(&env, &token_address),
        client,
        collection,
        recipient,
        seller: Address::generate(&env),
        payer,
        env,
    }
}

impl Fixture<'_> {
    fn set_time(&self, timestamp: u64) {
        self.env.ledger().with_mut(|l| l.timestamp = timestamp);
    }

    fn sell(&self) -> i128 {
        self.client
            .settle_sale(
                &self.collection,
                &self.token.address,
                &self.payer,
                &self.seller,
                &SALE,
            )
            .royalty_share
    }
}

#[test]
fn delay_defaults_to_zero_and_increase_is_immediate_without_one() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register(MarketplaceRoyalties, (&Address::generate(&env),));
    let client = SorobanForgeMarketplaceRoyaltiesClient::new(&env, &contract_id);
    let collection = Address::generate(&env);
    let recipient = Address::generate(&env);

    assert_eq!(client.get_royalty_increase_delay(&collection), 0);
    client.set_royalty(&collection, &recipient, &500_u32);
    client.set_royalty(&collection, &recipient, &900_u32);

    assert_eq!(client.get_royalty(&collection).bps, 900);
    assert_eq!(client.get_pending_royalty(&collection), None);
}

#[test]
fn first_registration_applies_immediately_even_with_a_delay_configured() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register(MarketplaceRoyalties, (&Address::generate(&env),));
    let client = SorobanForgeMarketplaceRoyaltiesClient::new(&env, &contract_id);
    let collection = Address::generate(&env);
    let recipient = Address::generate(&env);

    client.set_royalty_increase_delay(&collection, &DELAY);
    client.set_royalty(&collection, &recipient, &700_u32);

    assert_eq!(client.get_royalty(&collection).bps, 700);
    assert_eq!(client.get_pending_royalty(&collection), None);
}

#[test]
fn increase_is_scheduled_and_the_live_rate_is_unchanged() {
    let f = fixture();
    f.client.set_royalty(&f.collection, &f.recipient, &800_u32);

    assert_eq!(f.client.get_royalty(&f.collection).bps, 500);
    let pending = f.client.get_pending_royalty(&f.collection).unwrap();
    assert_eq!(pending.bps, 800);
    assert_eq!(pending.effective_at, START + DELAY);
    assert_eq!(
        pending.recipients,
        vec![
            &f.env,
            RoyaltyShare {
                recipient: f.recipient.clone(),
                bps: 800
            }
        ]
    );
}

#[test]
fn sale_just_before_the_change_applies_uses_the_old_rate() {
    let f = fixture();
    f.client.set_royalty(&f.collection, &f.recipient, &800_u32);

    f.set_time(START + DELAY - 1);
    let quote = f.client.quote_sale(&f.collection, &SALE);
    assert_eq!(quote.royalty_bps, 500);
    assert_eq!(f.sell(), 500);
    assert_eq!(f.token.balance(&f.recipient), 500);
    assert_eq!(f.client.get_royalty(&f.collection).bps, 500);
    assert!(f.client.get_pending_royalty(&f.collection).is_some());
}

#[test]
fn sale_just_after_the_change_applies_uses_the_new_rate() {
    let f = fixture();
    f.client.set_royalty(&f.collection, &f.recipient, &800_u32);

    f.set_time(START + DELAY);
    let quote = f.client.quote_sale(&f.collection, &SALE);
    assert_eq!(quote.royalty_bps, 800);
    assert_eq!(f.sell(), 800);
    assert_eq!(f.token.balance(&f.recipient), 800);
    assert_eq!(f.client.get_royalty(&f.collection).bps, 800);
    assert_eq!(f.client.get_pending_royalty(&f.collection), None);
}

#[test]
fn distribute_and_views_follow_the_same_boundary() {
    let f = fixture();
    f.client.set_royalty(&f.collection, &f.recipient, &800_u32);

    f.set_time(START + DELAY - 1);
    assert_eq!(
        f.client
            .preview_settlement(&f.collection, &SALE)
            .royalty_amount,
        500
    );
    assert_eq!(
        f.client
            .get_royalty_splits(&f.collection)
            .get(0)
            .unwrap()
            .bps,
        500
    );

    f.set_time(START + DELAY);
    assert_eq!(
        f.client
            .preview_settlement(&f.collection, &SALE)
            .royalty_amount,
        800
    );
    assert_eq!(
        f.client
            .get_royalty_splits(&f.collection)
            .get(0)
            .unwrap()
            .bps,
        800
    );
    let seller_net =
        f.client
            .distribute(&f.collection, &f.token.address, &f.payer, &f.seller, &SALE);
    assert_eq!(seller_net, SALE - 800);
    assert_eq!(f.token.balance(&f.recipient), 800);
}

#[test]
fn decrease_applies_at_once_and_cancels_a_pending_increase() {
    let f = fixture();
    f.client.set_royalty(&f.collection, &f.recipient, &800_u32);
    f.client.set_royalty(&f.collection, &f.recipient, &300_u32);

    assert_eq!(f.client.get_royalty(&f.collection).bps, 300);
    assert_eq!(f.client.get_pending_royalty(&f.collection), None);
    f.set_time(START + DELAY);
    assert_eq!(f.sell(), 300);
}

#[test]
fn decrease_applies_at_once_without_any_pending_increase() {
    let f = fixture();
    f.client.set_royalty(&f.collection, &f.recipient, &100_u32);

    assert_eq!(f.client.get_royalty(&f.collection).bps, 100);
    assert_eq!(f.client.get_pending_royalty(&f.collection), None);
    assert_eq!(f.sell(), 100);
}

#[test]
fn same_rate_reconfiguration_applies_at_once() {
    let f = fixture();
    let other = Address::generate(&f.env);
    f.client.set_royalty(&f.collection, &other, &500_u32);

    assert_eq!(f.client.get_royalty(&f.collection).recipient, other);
    assert_eq!(f.client.get_pending_royalty(&f.collection), None);
}

#[test]
fn a_new_increase_replaces_and_restarts_a_pending_one() {
    let f = fixture();
    f.client.set_royalty(&f.collection, &f.recipient, &800_u32);
    f.set_time(START + 100);
    f.client.set_royalty(&f.collection, &f.recipient, &600_u32);

    let pending = f.client.get_pending_royalty(&f.collection).unwrap();
    assert_eq!(pending.bps, 600);
    assert_eq!(pending.effective_at, START + 100 + DELAY);
    assert_eq!(f.client.get_royalty(&f.collection).bps, 500);
}

#[test]
fn increase_through_splits_is_delayed_and_applies_per_recipient() {
    let f = fixture();
    let second = Address::generate(&f.env);
    let splits = vec![
        &f.env,
        RoyaltyShare {
            recipient: f.recipient.clone(),
            bps: 500,
        },
        RoyaltyShare {
            recipient: second.clone(),
            bps: 300,
        },
    ];
    f.client.set_royalty_splits(&f.collection, &splits);

    f.set_time(START + DELAY - 1);
    assert_eq!(f.sell(), 500);
    assert_eq!(f.token.balance(&second), 0);

    f.set_time(START + DELAY);
    assert_eq!(f.sell(), 800);
    assert_eq!(f.token.balance(&second), 300);
    assert_eq!(f.client.get_royalty_splits(&f.collection), splits);
}

#[test]
fn a_due_increase_updates_the_recipient_collection_index_on_the_next_sale() {
    let f = fixture();
    let new_recipient = Address::generate(&f.env);
    f.client
        .set_royalty(&f.collection, &new_recipient, &800_u32);
    let listed = |who: &Address| f.client.get_recipient_collections(who, &0, &10).len();

    f.set_time(START + DELAY - 1);
    f.sell();
    assert_eq!((listed(&f.recipient), listed(&new_recipient)), (1, 0));

    f.set_time(START + DELAY);
    assert_eq!(f.sell(), 800);
    assert_eq!((listed(&f.recipient), listed(&new_recipient)), (0, 1));
    assert_eq!(f.client.get_pending_royalty(&f.collection), None);
}

#[test]
fn increase_above_the_collection_cap_is_rejected() {
    let f = fixture();
    f.client.set_max_royalty_cap(&f.collection, &700_u32);

    assert_eq!(
        f.client
            .try_set_royalty(&f.collection, &f.recipient, &800_u32)
            .unwrap_err()
            .unwrap(),
        ForgeError::InvalidInput
    );
    assert_eq!(f.client.get_pending_royalty(&f.collection), None);
}

#[test]
fn lowering_the_cap_below_a_pending_increase_is_rejected() {
    let f = fixture();
    f.client.set_royalty(&f.collection, &f.recipient, &800_u32);

    assert_eq!(
        f.client
            .try_set_max_royalty_cap(&f.collection, &700_u32)
            .unwrap_err()
            .unwrap(),
        ForgeError::InvalidInput
    );
    f.client.set_max_royalty_cap(&f.collection, &800_u32);
}

#[test]
fn rotation_accepted_while_an_increase_is_pending_survives_activation() {
    let f = fixture();
    f.client.set_royalty(&f.collection, &f.recipient, &800_u32);
    let new_recipient = Address::generate(&f.env);
    f.client
        .propose_recipient_rotation(&f.collection, &f.recipient, &new_recipient);
    f.client
        .accept_recipient_rotation(&f.collection, &f.recipient);

    f.set_time(START + DELAY);
    assert_eq!(f.sell(), 800);
    assert_eq!(f.token.balance(&new_recipient), 800);
    assert_eq!(f.token.balance(&f.recipient), 0);
    assert_eq!(f.client.get_royalty(&f.collection).recipient, new_recipient);
}

#[test]
fn delay_is_bounded_and_readable() {
    let f = fixture();
    assert_eq!(f.client.get_royalty_increase_delay(&f.collection), DELAY);

    f.client
        .set_royalty_increase_delay(&f.collection, &MAX_ROYALTY_INCREASE_DELAY);
    assert_eq!(
        f.client.get_royalty_increase_delay(&f.collection),
        MAX_ROYALTY_INCREASE_DELAY
    );
    assert_eq!(
        f.client
            .try_set_royalty_increase_delay(&f.collection, &(MAX_ROYALTY_INCREASE_DELAY + 1))
            .unwrap_err()
            .unwrap(),
        ForgeError::InvalidInput
    );
}

#[test]
fn setting_the_delay_requires_collection_authorization() {
    let env = Env::default();
    let contract_id = env.register(MarketplaceRoyalties, (&Address::generate(&env),));
    let client = SorobanForgeMarketplaceRoyaltiesClient::new(&env, &contract_id);
    let collection = Address::generate(&env);

    assert!(client
        .try_set_royalty_increase_delay(&collection, &DELAY)
        .is_err());
    assert_eq!(client.get_royalty_increase_delay(&collection), 0);
}

#[test]
fn touch_ttl_and_status_are_unaffected_by_a_pending_increase() {
    let f = fixture();
    f.client.set_royalty(&f.collection, &f.recipient, &800_u32);
    f.client.touch_ttl(&f.collection);
    assert_eq!(
        f.client.get_royalty(&f.collection).status,
        RoyaltyStatus::Active
    );
    assert!(f.client.get_pending_royalty(&f.collection).is_some());
}
