//! Listing of configured collections (issue #861).

use super::*;
use soroban_forge_shared_utils::ttl::{BUMP_AMOUNT, BUMP_THRESHOLD};
use soroban_forge_test_utils::{advance_ledger_to, entry_ttl};
use soroban_sdk::testutils::Address as _;

fn setup() -> (Env, SorobanForgeMarketplaceRoyaltiesClient<'static>) {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register(MarketplaceRoyalties, (&Address::generate(&env),));
    let client = SorobanForgeMarketplaceRoyaltiesClient::new(&env, &contract_id);
    (env, client)
}

fn configure(
    env: &Env,
    client: &SorobanForgeMarketplaceRoyaltiesClient,
    count: u32,
) -> std::vec::Vec<Address> {
    (0..count)
        .map(|_| {
            let collection = Address::generate(env);
            client.set_royalty(&collection, &Address::generate(env), &500);
            collection
        })
        .collect()
}

#[test]
fn empty_registry_lists_nothing() {
    let (_env, client) = setup();
    let page = client.get_configured_collections(&0, &MAX_COLLECTION_PAGE_SIZE);
    assert!(page.collections.is_empty());
    assert_eq!(page.next_cursor, None);
}

#[test]
fn one_page_lists_every_collection_in_configuration_order() {
    let (env, client) = setup();
    let expected = configure(&env, &client, 3);
    let page = client.get_configured_collections(&0, &3);
    assert_eq!(
        page.collections.iter().collect::<std::vec::Vec<_>>(),
        expected
    );
    assert_eq!(page.next_cursor, None);
}

#[test]
fn multiple_pages_cover_every_collection_exactly_once() {
    let (env, client) = setup();
    let expected = configure(&env, &client, 5);
    let mut listed = std::vec::Vec::new();
    let mut sizes = std::vec::Vec::new();
    let mut cursor = Some(0);
    while let Some(at) = cursor {
        let page = client.get_configured_collections(&at, &2);
        sizes.push(page.collections.len());
        listed.extend(page.collections.iter());
        cursor = page.next_cursor;
    }
    assert_eq!(sizes, [2, 2, 1]);
    assert_eq!(listed, expected);
}

#[test]
fn cursor_past_the_end_returns_an_empty_page() {
    let (env, client) = setup();
    configure(&env, &client, 2);
    for cursor in [2, u32::MAX] {
        let page = client.get_configured_collections(&cursor, &MAX_COLLECTION_PAGE_SIZE);
        assert!(page.collections.is_empty());
        assert_eq!(page.next_cursor, None);
    }
}

#[test]
fn page_size_outside_bounds_is_rejected() {
    let (_env, client) = setup();
    for limit in [0, MAX_COLLECTION_PAGE_SIZE + 1] {
        assert_eq!(
            client.try_get_configured_collections(&0, &limit),
            Err(Ok(ForgeError::InvalidInput))
        );
    }
}

#[test]
fn reconfiguring_does_not_add_a_duplicate() {
    let (env, client) = setup();
    let collection = configure(&env, &client, 1).remove(0);
    let recipient = Address::generate(&env);
    client.set_royalty(&collection, &recipient, &100);
    client.set_royalty_splits(
        &collection,
        &soroban_sdk::vec![
            &env,
            RoyaltyShare {
                recipient,
                bps: 200
            }
        ],
    );
    let page = client.get_configured_collections(&0, &MAX_COLLECTION_PAGE_SIZE);
    assert_eq!(page.collections, soroban_sdk::vec![&env, collection]);
}

#[test]
fn split_configuration_adds_to_the_index() {
    let (env, client) = setup();
    let collection = Address::generate(&env);
    client.set_royalty_splits(
        &collection,
        &soroban_sdk::vec![
            &env,
            RoyaltyShare {
                recipient: Address::generate(&env),
                bps: 200
            }
        ],
    );
    let page = client.get_configured_collections(&0, &1);
    assert_eq!(page.collections, soroban_sdk::vec![&env, collection]);
}

#[test]
fn rejected_configuration_is_not_indexed() {
    let (env, client) = setup();
    let result =
        client.try_set_royalty(&Address::generate(&env), &Address::generate(&env), &10_001);
    assert!(result.is_err());
    assert!(client
        .get_configured_collections(&0, &1)
        .collections
        .is_empty());
}

#[test]
fn listing_requires_no_authorization() {
    let (env, client) = setup();
    let expected = configure(&env, &client, 1);
    env.set_auths(&[]);
    let page = client.get_configured_collections(&0, &1);
    assert_eq!(page.collections.get(0), Some(expected[0].clone()));
}

#[test]
fn touch_ttl_extends_the_index_entries() {
    let (env, client) = setup();
    let collection = configure(&env, &client, 1).remove(0);
    let keys = [
        DataKey::CollectionCount,
        DataKey::CollectionAt(0),
        DataKey::CollectionPosition(collection.clone()),
    ];
    let sequence = env.ledger().sequence() + BUMP_AMOUNT - BUMP_THRESHOLD + 1;
    advance_ledger_to(&env, sequence, env.ledger().timestamp());
    client.touch_ttl(&collection);
    for key in &keys {
        assert_eq!(entry_ttl(&env, &client.address, key), BUMP_AMOUNT);
    }
}
