//! Snapshot voting and delegation: balance checkpoints, creation-time vote
//! weight, delegated power, double-spend conflicts, events, wrong-signer
//! rejection and a property test over random transfer / delegation / vote
//! sequences.

use crate::{
    events, DaoGovernance, ProposalState, SorobanForgeDaoGovernanceClient, MAX_CHECKPOINTS,
};
use proptest::prelude::*;
use proptest::test_runner::RngSeed;
use soroban_forge_shared_utils::ForgeError;
use soroban_forge_test_utils::MockTarget;
use soroban_sdk::events::Event as _;
use soroban_sdk::testutils::{Address as _, Events as _, Ledger as _, MockAuth, MockAuthInvoke};
use soroban_sdk::token::{StellarAssetClient, TokenClient};
use soroban_sdk::{Address, Bytes, Env, IntoVal, InvokeError};

const DURATION: u64 = 86_400;
const BAL: i128 = 100;

struct Fx {
    env: Env,
    contract: Address,
    token: Address,
    target: Address,
    proposer: Address,
    /// Four holders, each minted and checkpointed with `BAL`.
    users: [Address; 4],
}

impl Fx {
    fn new() -> Self {
        let env = Env::default();
        env.mock_all_auths();
        let admin = Address::generate(&env);
        let token = env.register_stellar_asset_contract_v2(admin).address();
        let mint = StellarAssetClient::new(&env, &token);
        let contract = env.register(DaoGovernance, ());
        let client = SorobanForgeDaoGovernanceClient::new(&env, &contract);
        let proposer = Address::generate(&env);
        let treasury = Address::generate(&env);
        client.initialize(&token);
        client.configure_bond(&token, &1, &treasury);
        mint.mint(&proposer, &1_000);
        let users: [Address; 4] = core::array::from_fn(|_| Address::generate(&env));
        for u in &users {
            mint.mint(u, &BAL);
            client.checkpoint(u);
        }
        let target = env.register(MockTarget, ());
        let fx = Self {
            env,
            contract,
            token,
            target,
            proposer,
            users,
        };
        fx.next_ledger();
        fx
    }

    fn dao(&self) -> SorobanForgeDaoGovernanceClient<'_> {
        SorobanForgeDaoGovernanceClient::new(&self.env, &self.contract)
    }

    fn mint(&self) -> StellarAssetClient<'_> {
        StellarAssetClient::new(&self.env, &self.token)
    }

    fn next_ledger(&self) {
        self.env.ledger().with_mut(|l| l.sequence_number += 1);
    }

    fn propose(&self) -> u64 {
        self.dao().propose(
            &self.proposer,
            &self.target,
            &Bytes::from_array(&self.env, &[1]),
            &DURATION,
            &soroban_sdk::Vec::new(&self.env),
            &None,
        )
    }
}

#[test]
fn weight_is_fixed_at_proposal_creation() {
    let fx = Fx::new();
    let dao = fx.dao();
    let id = fx.propose();

    // Tokens minted or received after creation add nothing.
    fx.mint().mint(&fx.users[0], &500);
    fx.mint().mint(&fx.users[1], &500);
    dao.checkpoint(&fx.users[0]);
    assert_eq!(dao.get_snapshot_balance(&id, &fx.users[0]), BAL);
    assert_eq!(dao.get_voting_power_at(&id, &fx.users[1]), BAL);

    dao.vote(&id, &fx.users[0], &true);
    dao.vote(&id, &fx.users[1], &false);
    let p = dao.get_proposal(&id);
    assert_eq!((p.for_votes, p.against_votes), (BAL, BAL));
    assert_eq!(dao.get_vote_receipt(&id, &fx.users[0]).weight, BAL);
}

#[test]
fn weight_is_capped_by_live_balance_so_moved_tokens_never_count_twice() {
    let fx = Fx::new();
    let dao = fx.dao();
    let id = fx.propose();
    let tc = TokenClient::new(&fx.env, &fx.token);

    // users[0] sends everything to users[1] after creation.
    tc.transfer(&fx.users[0], &fx.users[1], &BAL);
    assert_eq!(dao.get_snapshot_balance(&id, &fx.users[0]), 0);
    assert_eq!(
        dao.try_vote(&id, &fx.users[0], &true).unwrap_err().unwrap(),
        ForgeError::InvalidInput
    );
    // users[1] still only carries its own snapshot, not the received tokens.
    dao.vote(&id, &fx.users[1], &true);
    assert_eq!(dao.get_proposal(&id).for_votes, BAL);
}

#[test]
fn no_checkpoint_before_creation_means_no_weight() {
    let fx = Fx::new();
    let dao = fx.dao();
    let late = Address::generate(&fx.env);
    fx.mint().mint(&late, &BAL);
    let id = fx.propose();

    // A checkpoint taken after the proposal exists does not count for it.
    fx.next_ledger();
    dao.checkpoint(&late);
    assert_eq!(dao.get_snapshot_balance(&id, &late), 0);
    assert_eq!(
        dao.try_vote(&id, &late, &true).unwrap_err().unwrap(),
        ForgeError::InvalidInput
    );
    // The same-ledger case is excluded too (strictly-before rule).
    let id2 = fx.propose();
    dao.checkpoint(&late);
    assert_eq!(dao.get_snapshot_balance(&id2, &late), 0);
    // It does count for a proposal created in a later ledger.
    fx.next_ledger();
    let id3 = fx.propose();
    assert_eq!(dao.get_snapshot_balance(&id3, &late), BAL);
}

#[test]
fn delegate_votes_with_snapshot_weight_of_delegators() {
    let fx = Fx::new();
    let dao = fx.dao();
    let [a, b, c, _] = &fx.users;
    dao.delegate(a, b);
    dao.delegate(c, b);
    fx.next_ledger();
    let id = fx.propose();

    assert_eq!(dao.get_voting_power_at(&id, b), 3 * BAL);
    assert_eq!(dao.get_voting_power_at(&id, a), 0);
    // A delegator cannot vote directly while delegated.
    assert_eq!(
        dao.try_vote(&id, a, &true).unwrap_err().unwrap(),
        ForgeError::InvalidInput
    );
    dao.vote(&id, b, &true);
    assert_eq!(dao.get_proposal(&id).for_votes, 3 * BAL);
    assert_eq!(dao.get_vote_receipt(&id, b).weight, 3 * BAL);
}

#[test]
fn delegated_tokens_received_after_creation_add_nothing() {
    let fx = Fx::new();
    let dao = fx.dao();
    let [a, b, ..] = &fx.users;
    dao.delegate(a, b);
    fx.next_ledger();
    let id = fx.propose();
    fx.mint().mint(a, &1_000);
    assert_eq!(dao.get_voting_power_at(&id, b), 2 * BAL);
    // The next proposal sees a's new balance once it is checkpointed.
    dao.checkpoint(a);
    fx.next_ledger();
    let id2 = fx.propose();
    assert_eq!(dao.get_voting_power_at(&id2, b), BAL + 1_100);
}

#[test]
fn undelegating_after_the_delegate_voted_cannot_double_count() {
    let fx = Fx::new();
    let dao = fx.dao();
    let [a, b, ..] = &fx.users;
    dao.delegate(a, b);
    fx.next_ledger();
    let id = fx.propose();
    dao.vote(&id, b, &true);
    dao.undelegate(a);

    assert_eq!(dao.get_voting_power_at(&id, a), 0);
    assert_eq!(
        dao.try_vote(&id, a, &false).unwrap_err().unwrap(),
        ForgeError::InvalidInput
    );
    let p = dao.get_proposal(&id);
    assert_eq!((p.for_votes, p.against_votes), (2 * BAL, 0));
}

#[test]
fn voting_directly_then_delegating_cannot_double_count() {
    let fx = Fx::new();
    let dao = fx.dao();
    let [a, b, ..] = &fx.users;
    let id = fx.propose();
    dao.vote(&id, a, &false);
    dao.delegate(a, b);
    // a's weight is already spent on this proposal; b only has its own.
    assert_eq!(dao.get_voting_power_at(&id, b), BAL);
    dao.vote(&id, b, &true);
    let p = dao.get_proposal(&id);
    assert_eq!((p.for_votes, p.against_votes), (BAL, BAL));
}

#[test]
fn redelegation_moves_power_between_delegates() {
    let fx = Fx::new();
    let dao = fx.dao();
    let [a, b, c, _] = &fx.users;
    dao.delegate(a, b);
    dao.delegate(a, c);
    fx.next_ledger();
    let id = fx.propose();
    assert_eq!(dao.get_voting_power_at(&id, b), BAL);
    assert_eq!(dao.get_voting_power_at(&id, c), 2 * BAL);
}

#[test]
fn bond_custody_and_execution_still_work_with_snapshot_votes() {
    let fx = Fx::new();
    let dao = fx.dao();
    let tc = TokenClient::new(&fx.env, &fx.token);
    let [a, b, ..] = &fx.users;
    dao.delegate(a, b);
    fx.next_ledger();
    let before = tc.balance(&fx.proposer);
    let id = fx.propose();
    assert_eq!(tc.balance(&fx.contract), 1);
    dao.vote(&id, b, &true);
    fx.env.ledger().set_timestamp(DURATION);
    dao.execute(&id);
    assert_eq!(dao.get_proposal(&id).state, ProposalState::Succeeded);
    dao.execute(&id);
    assert_eq!(dao.get_proposal(&id).state, ProposalState::Executed);
    assert_eq!(tc.balance(&fx.contract), 0);
    assert_eq!(tc.balance(&fx.proposer), before);
}

#[test]
fn revise_vote_keeps_the_snapshot_weight() {
    let fx = Fx::new();
    let dao = fx.dao();
    let [a, b, ..] = &fx.users;
    dao.delegate(a, b);
    fx.next_ledger();
    let id = fx.propose();
    dao.vote(&id, b, &true);
    TokenClient::new(&fx.env, &fx.token).transfer(b, a, &BAL);
    dao.revise_vote(&id, b, &false);
    let p = dao.get_proposal(&id);
    assert_eq!((p.for_votes, p.against_votes), (0, 2 * BAL));
}

#[test]
fn legacy_proposal_without_snapshot_uses_live_balance() {
    let fx = Fx::new();
    let dao = fx.dao();
    let id = fx.propose();
    let stranger = Address::generate(&fx.env);
    fx.mint().mint(&stranger, &7);
    fx.env.as_contract(&fx.contract, || {
        fx.env
            .storage()
            .instance()
            .remove(&crate::DataKey::ProposalSnapshot(id));
    });
    assert_eq!(dao.get_snapshot_balance(&id, &stranger), 7);
    dao.vote(&id, &stranger, &true);
    assert_eq!(dao.get_proposal(&id).for_votes, 7);
}

#[test]
fn checkpoint_history_is_bounded() {
    let fx = Fx::new();
    let dao = fx.dao();
    let u = &fx.users[0];
    for i in 0..(MAX_CHECKPOINTS + 4) {
        fx.mint().mint(u, &1);
        fx.next_ledger();
        dao.checkpoint(u);
        // Same-ledger re-checkpoint overwrites instead of growing history.
        if i == 0 {
            dao.checkpoint(u);
        }
    }
    let len = fx.env.as_contract(&fx.contract, || {
        fx.env
            .storage()
            .persistent()
            .get::<_, soroban_sdk::Vec<(u32, i128)>>(&crate::DataKey::Checkpoints(u.clone()))
            .unwrap()
            .len()
    });
    assert_eq!(len, MAX_CHECKPOINTS);
}

#[test]
fn snapshot_and_checkpoint_events_are_emitted() {
    let fx = Fx::new();
    let dao = fx.dao();
    let id = fx.propose();
    let ledger = fx.env.ledger().sequence();
    assert!(fx
        .env
        .events()
        .all()
        .filter_by_contract(&fx.contract)
        .events()
        .contains(
            &events::SnapshotRecorded {
                proposal_id: id,
                snapshot_ledger: ledger,
            }
            .to_xdr(&fx.env, &fx.contract)
        ));

    dao.checkpoint(&fx.users[0]);
    assert_eq!(
        fx.env
            .events()
            .all()
            .filter_by_contract(&fx.contract)
            .events(),
        std::vec![events::BalanceCheckpointed {
            account: fx.users[0].clone(),
            ledger,
            balance: BAL,
        }
        .to_xdr(&fx.env, &fx.contract)]
        .as_slice()
    );
}

#[test]
fn delegate_requires_the_delegators_own_signature() {
    let fx = Fx::new();
    let dao = fx.dao();
    let [a, b, c, _] = &fx.users;
    // c signs a delegation naming a as `from`: the host must reject it.
    fx.env.mock_auths(&[MockAuth {
        address: c,
        invoke: &MockAuthInvoke {
            contract: &fx.contract,
            fn_name: "delegate",
            args: (a, b).into_val(&fx.env),
            sub_invokes: &[],
        },
    }]);
    assert!(matches!(
        dao.try_delegate(a, b),
        Err(Err(InvokeError::Abort))
    ));
    assert_eq!(dao.get_delegate(a), None);
    // The right signer succeeds.
    fx.env.mock_auths(&[MockAuth {
        address: a,
        invoke: &MockAuthInvoke {
            contract: &fx.contract,
            fn_name: "delegate",
            args: (a, b).into_val(&fx.env),
            sub_invokes: &[],
        },
    }]);
    dao.delegate(a, b);
    assert_eq!(dao.get_delegate(a), Some(b.clone()));
}

#[test]
fn undelegate_and_vote_reject_the_wrong_signer() {
    let fx = Fx::new();
    let dao = fx.dao();
    let [a, b, c, _] = &fx.users;
    dao.delegate(a, b);
    fx.next_ledger();
    let id = fx.propose();

    fx.env.mock_auths(&[MockAuth {
        address: c,
        invoke: &MockAuthInvoke {
            contract: &fx.contract,
            fn_name: "undelegate",
            args: (a,).into_val(&fx.env),
            sub_invokes: &[],
        },
    }]);
    assert!(matches!(
        dao.try_undelegate(a),
        Err(Err(InvokeError::Abort))
    ));
    assert_eq!(dao.get_delegate(a), Some(b.clone()));

    fx.env.mock_auths(&[MockAuth {
        address: c,
        invoke: &MockAuthInvoke {
            contract: &fx.contract,
            fn_name: "vote",
            args: (id, b, true).into_val(&fx.env),
            sub_invokes: &[],
        },
    }]);
    assert!(matches!(
        dao.try_vote(&id, b, &true),
        Err(Err(InvokeError::Abort))
    ));
    assert_eq!(dao.get_proposal(&id).for_votes, 0);
}

#[derive(Clone, Debug)]
enum Op {
    Transfer(usize, usize, i128),
    Delegate(usize, usize),
    Undelegate(usize),
    Vote(usize, bool),
    Propose,
}

fn ops() -> impl Strategy<Value = std::vec::Vec<Op>> {
    prop::collection::vec(
        prop_oneof![
            (0..4usize, 0..4usize, 1i128..=BAL).prop_map(|(f, t, a)| Op::Transfer(f, t, a)),
            (0..4usize, 0..4usize).prop_map(|(f, t)| Op::Delegate(f, t)),
            (0..4usize).prop_map(Op::Undelegate),
            (0..4usize, any::<bool>()).prop_map(|(v, s)| Op::Vote(v, s)),
            Just(Op::Propose),
        ],
        6..=30,
    )
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 16,
        rng_seed: RngSeed::Fixed(1002),
        ..ProptestConfig::default()
    })]

    /// Under any interleaving of transfers, delegations and votes, the total
    /// weight cast on a proposal never exceeds the snapshot supply, equals the
    /// sum of receipt weights, and each account's weight is spent at most once.
    #[test]
    fn cast_weight_never_exceeds_snapshot_supply(steps in ops()) {
        let fx = Fx::new();
        let dao = fx.dao();
        let tc = TokenClient::new(&fx.env, &fx.token);
        let mut proposals: std::vec::Vec<u64> = std::vec![fx.propose()];
        for step in steps {
            match step {
                Op::Transfer(f, t, a) if f != t => {
                    let a = a.min(tc.balance(&fx.users[f]));
                    if a > 0 {
                        tc.transfer(&fx.users[f], &fx.users[t], &a);
                    }
                }
                Op::Transfer(..) => {}
                Op::Delegate(f, t) => {
                    let _ = dao.try_delegate(&fx.users[f], &fx.users[t]);
                }
                Op::Undelegate(f) => {
                    dao.undelegate(&fx.users[f]);
                }
                Op::Vote(v, s) => {
                    let id = *proposals.last().unwrap();
                    let _ = dao.try_vote(&id, &fx.users[v], &s);
                }
                Op::Propose => {
                    fx.next_ledger();
                    if proposals.len() < 3 {
                        proposals.push(fx.propose());
                    }
                }
            }
            for id in &proposals {
                let p = dao.get_proposal(id);
                let mut sum = 0;
                for u in &fx.users {
                    sum += dao.get_vote_receipt(id, u).weight;
                }
                prop_assert_eq!(p.for_votes + p.against_votes, sum);
                prop_assert!(sum <= BAL * 4);
            }
        }
    }
}
