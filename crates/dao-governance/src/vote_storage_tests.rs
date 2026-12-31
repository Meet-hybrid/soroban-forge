//! Votes must not accumulate in the contract's single instance entry, which
//! the network caps in size and loads on every call.
use super::*;

use soroban_sdk::testutils::storage::Instance as _;

use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::token::StellarAssetClient;
use soroban_sdk::{Bytes, Env, Vec as SorobanVec};

const VOTERS: usize = 30;

struct World {
    env: Env,
    dao: SorobanForgeDaoGovernanceClient<'static>,
    contract: Address,
    voters: std::vec::Vec<Address>,
    proposal: u64,
}

fn world() -> World {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(1_000);
    let token = env
        .register_stellar_asset_contract_v2(Address::generate(&env))
        .address();
    let contract = env.register(DaoGovernance, (&Address::generate(&env),));
    let dao = SorobanForgeDaoGovernanceClient::new(&env, &contract);
    let voters: std::vec::Vec<Address> = (0..VOTERS).map(|_| Address::generate(&env)).collect();
    dao.initialize(&token);
    dao.configure_bond(&token, &100, &voters[0]);
    for voter in &voters {
        StellarAssetClient::new(&env, &token).mint(voter, &1_000);
        dao.deposit_votes(voter, &500);
    }
    env.ledger().with_mut(|l| l.sequence_number += 1);
    let proposal = dao.propose(
        &voters[0],
        &voters[0],
        &Bytes::from_slice(&env, b"action"),
        &86_400,
        &SorobanVec::new(&env),
        &None,
    );
    World {
        env,
        dao,
        contract,
        voters,
        proposal,
    }
}

#[test]
fn voting_does_not_grow_the_shared_contract_entry() {
    let w = world();
    let entries = || {
        w.env
            .as_contract(&w.contract, || w.env.storage().instance().all().len())
    };
    let before = entries();
    for (index, voter) in w.voters.iter().enumerate() {
        if index % 3 == 0 {
            w.dao.vote_abstain(&w.proposal, voter);
        } else {
            w.dao.vote(&w.proposal, voter, &(index % 2 == 0));
        }
    }
    w.dao.revise_vote(&w.proposal, &w.voters[1], &true);
    assert_eq!(entries(), before);
}

#[test]
fn votes_recorded_by_an_older_version_still_count() {
    let w = world();
    let voter = w.voters[1].clone();
    // The layout before this change kept vote records in instance storage.
    w.env.as_contract(&w.contract, || {
        let store = w.env.storage().instance();
        store.set(&DataKey::Vote(w.proposal, voter.clone()), &true);
        store.set(
            &DataKey::VoteReceipt(w.proposal, voter.clone()),
            &VoteReceipt {
                has_voted: true,
                support: None,
                weight: 500,
            },
        );
        store.set(&DataKey::AbstainVotes(w.proposal), &500_i128);
    });

    assert!(w.dao.has_voted(&w.proposal, &voter));
    assert_eq!(w.dao.get_abstain_votes(&w.proposal), 500);
    assert_eq!(
        w.dao.try_vote(&w.proposal, &voter, &true),
        Err(Ok(ForgeError::InvalidInput))
    );
    // New votes add to the old total instead of restarting it.
    w.dao.vote_abstain(&w.proposal, &w.voters[2]);
    assert_eq!(w.dao.get_abstain_votes(&w.proposal), 1_000);
}
