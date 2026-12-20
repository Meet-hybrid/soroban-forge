use crate::{DaoGovernance, SorobanForgeDaoGovernanceClient};
use soroban_forge_shared_utils::ForgeError;
use soroban_forge_test_utils::MockTarget;
use soroban_sdk::testutils::Address as _;
use soroban_sdk::token::{Client as TokenClient, StellarAssetClient};
use soroban_sdk::{Address, Bytes, Env, Vec};

const DURATION: u64 = 86_400;

struct Fixture<'a> {
    env: &'a Env,
    client: SorobanForgeDaoGovernanceClient<'a>,
    token: TokenClient<'a>,
    mint: StellarAssetClient<'a>,
    proposer: Address,
    target: Address,
}

fn setup(env: &Env) -> Fixture<'_> {
    env.mock_all_auths();
    let proposer = Address::generate(env);
    let treasury = Address::generate(env);
    let token_addr = env
        .register_stellar_asset_contract_v2(proposer.clone())
        .address();
    let mint = StellarAssetClient::new(env, &token_addr);
    let token = TokenClient::new(env, &token_addr);
    mint.mint(&proposer, &1_000);

    let dao = env.register(DaoGovernance, ());
    let client = SorobanForgeDaoGovernanceClient::new(env, &dao);
    client.configure_bond(&token_addr, &1, &treasury);
    client.initialize(&token_addr);
    let target = env.register(MockTarget, ());

    Fixture {
        env,
        client,
        token,
        mint,
        proposer,
        target,
    }
}

fn create_proposal(f: &Fixture<'_>) -> u64 {
    f.client.propose(
        &f.proposer,
        &f.target,
        &Bytes::from_array(f.env, &[1]),
        &DURATION,
        &Vec::new(f.env),
        &None,
    )
}

#[test]
fn vote_uses_snapshot_balance_after_partial_transfer() {
    let env = Env::default();
    let f = setup(&env);

    let alice = Address::generate(&env);
    let bob = Address::generate(&env);
    f.mint.mint(&alice, &100);
    f.mint.mint(&bob, &50);

    f.client.register_voter(&alice);
    f.client.register_voter(&bob);

    let proposal_id = create_proposal(&f);
    assert_eq!(
        f.client.get_snapshot_balance(&proposal_id, &alice),
        Some(100)
    );
    assert_eq!(f.client.get_snapshot_balance(&proposal_id, &bob), Some(50));

    // Move tokens after proposal creation.
    f.token.transfer(&alice, &bob, &40);
    assert_eq!(f.token.balance(&alice), 60);
    assert_eq!(f.token.balance(&bob), 90);

    // Votes must use the proposal-creation snapshot balances.
    f.client.vote(&proposal_id, &alice, &true);
    f.client.vote(&proposal_id, &bob, &false);

    let proposal = f.client.get_proposal(&proposal_id);
    assert_eq!(proposal.for_votes, 100);
    assert_eq!(proposal.against_votes, 50);
    assert_eq!(f.client.get_voter_weight(&proposal_id, &alice), 100);
    assert_eq!(f.client.get_voter_weight(&proposal_id, &bob), 50);
}

#[test]
fn transferring_all_tokens_after_proposal_still_votes_with_snapshot() {
    let env = Env::default();
    let f = setup(&env);

    let alice = Address::generate(&env);
    let recipient = Address::generate(&env);
    f.mint.mint(&alice, &100);
    f.client.register_voter(&alice);

    let proposal_id = create_proposal(&f);

    // Alice transfers her entire balance away after proposal creation.
    f.token.transfer(&alice, &recipient, &100);
    assert_eq!(f.token.balance(&alice), 0);

    // Alice can still vote with her snapshotted balance of 100.
    f.client.vote(&proposal_id, &alice, &true);
    let proposal = f.client.get_proposal(&proposal_id);
    assert_eq!(proposal.for_votes, 100);
    assert_eq!(f.client.get_voter_weight(&proposal_id, &alice), 100);
}

#[test]
fn receiving_tokens_after_proposal_with_zero_snapshot_cannot_vote() {
    let env = Env::default();
    let f = setup(&env);

    let alice = Address::generate(&env);
    let charlie = Address::generate(&env);
    f.mint.mint(&alice, &100);
    f.client.register_voter(&alice);
    f.client.register_voter(&charlie);

    let proposal_id = create_proposal(&f);
    assert_eq!(
        f.client.get_snapshot_balance(&proposal_id, &charlie),
        Some(0)
    );

    // Alice votes, then transfers all tokens to Charlie.
    f.client.vote(&proposal_id, &alice, &true);
    f.token.transfer(&alice, &charlie, &100);
    assert_eq!(f.token.balance(&charlie), 100);

    // Charlie had 0 tokens at snapshot time, so voting is rejected (no double-voting).
    assert_eq!(
        f.client.try_vote(&proposal_id, &charlie, &true),
        Err(Ok(ForgeError::InvalidInput))
    );
    assert_eq!(f.client.get_proposal(&proposal_id).for_votes, 100);
}

#[test]
fn multiple_concurrent_proposals_keep_independent_snapshots() {
    let env = Env::default();
    let f = setup(&env);

    let alice = Address::generate(&env);
    let bob = Address::generate(&env);
    f.mint.mint(&alice, &100);
    f.mint.mint(&bob, &50);
    f.client.register_voter(&alice);
    f.client.register_voter(&bob);

    let p1 = create_proposal(&f);

    // Transfer between p1 and p2.
    f.token.transfer(&alice, &bob, &40);
    let p2 = create_proposal(&f);

    // Transfer remaining tokens after p2.
    f.token.transfer(&alice, &bob, &60);
    assert_eq!(f.token.balance(&alice), 0);
    assert_eq!(f.token.balance(&bob), 150);

    // p1 uses snapshot (100, 50).
    f.client.vote(&p1, &alice, &true);
    f.client.vote(&p1, &bob, &false);
    let prop1 = f.client.get_proposal(&p1);
    assert_eq!(prop1.for_votes, 100);
    assert_eq!(prop1.against_votes, 50);

    // p2 uses snapshot (60, 90).
    f.client.vote(&p2, &alice, &true);
    f.client.vote(&p2, &bob, &false);
    let prop2 = f.client.get_proposal(&p2);
    assert_eq!(prop2.for_votes, 60);
    assert_eq!(prop2.against_votes, 90);
}

#[test]
fn delegation_uses_snapshot_balances_after_transfer() {
    let env = Env::default();
    let f = setup(&env);

    let alice = Address::generate(&env);
    let bob = Address::generate(&env);
    let charlie = Address::generate(&env);
    f.mint.mint(&alice, &100);
    f.mint.mint(&bob, &50);

    // Delegation automatically tracks both delegator and delegate.
    f.client.delegate(&alice, &bob);

    let proposal_id = create_proposal(&f);
    assert_eq!(
        f.client.get_snapshot_balance(&proposal_id, &alice),
        Some(100)
    );
    assert_eq!(f.client.get_snapshot_balance(&proposal_id, &bob), Some(50));

    // Move Alice's tokens away after proposal creation.
    f.token.transfer(&alice, &charlie, &100);
    assert_eq!(f.token.balance(&alice), 0);

    // Bob's vote uses the snapshotted balances (50 + 100 = 150).
    f.client.vote(&proposal_id, &bob, &true);
    assert_eq!(f.client.get_proposal(&proposal_id).for_votes, 150);
    assert_eq!(f.client.get_voter_weight(&proposal_id, &bob), 150);
}

#[test]
fn revise_vote_preserves_snapshot_weight_after_transfer() {
    let env = Env::default();
    let f = setup(&env);

    let alice = Address::generate(&env);
    let bob = Address::generate(&env);
    f.mint.mint(&alice, &100);
    f.client.register_voter(&alice);

    let proposal_id = create_proposal(&f);
    f.token.transfer(&alice, &bob, &80);

    f.client.vote(&proposal_id, &alice, &true);
    assert_eq!(f.client.get_proposal(&proposal_id).for_votes, 100);

    f.token.transfer(&alice, &bob, &20);
    f.client.revise_vote(&proposal_id, &alice, &false);

    let proposal = f.client.get_proposal(&proposal_id);
    assert_eq!(proposal.for_votes, 0);
    assert_eq!(proposal.against_votes, 100);
}

#[test]
fn get_snapshot_balance_edge_cases() {
    let env = Env::default();
    let f = setup(&env);

    let alice = Address::generate(&env);
    let untracked = Address::generate(&env);

    // Duplicate registration is idempotent.
    f.client.register_voter(&alice);
    f.client.register_voter(&alice);

    // Unknown proposal returns NotFound.
    assert_eq!(
        f.client.try_get_snapshot_balance(&999, &alice),
        Err(Ok(ForgeError::NotFound))
    );

    let proposal_id = create_proposal(&f);
    assert_eq!(f.client.get_snapshot_balance(&proposal_id, &alice), Some(0));
    assert_eq!(
        f.client.get_snapshot_balance(&proposal_id, &untracked),
        None
    );
}
