//! Snapshot voting and delegation: locked deposits, creation-time vote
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
    /// Four holders, each with `BAL` locked and an empty wallet.
    users: [Address; 4],
}

impl Fx {
    fn new() -> Self {
        let env = Env::default();
        env.mock_all_auths();
        let admin = Address::generate(&env);
        let token = env.register_stellar_asset_contract_v2(admin).address();
        let mint = StellarAssetClient::new(&env, &token);
        let contract = env.register(DaoGovernance, (&Address::generate(&env),));
        let client = SorobanForgeDaoGovernanceClient::new(&env, &contract);
        let proposer = Address::generate(&env);
        let treasury = Address::generate(&env);
        client.initialize(&token);
        client.configure_bond(&token, &1, &treasury);
        mint.mint(&proposer, &1_000);
        let users: [Address; 4] = core::array::from_fn(|_| Address::generate(&env));
        for u in &users {
            mint.mint(u, &BAL);
            client.deposit_votes(u, &BAL);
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

    fn tokens(&self) -> TokenClient<'_> {
        TokenClient::new(&self.env, &self.token)
    }

    /// Mint `amount` to `who` and lock it.
    fn deposit(&self, who: &Address, amount: i128) {
        self.mint().mint(who, &amount);
        self.dao().deposit_votes(who, &amount);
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
    fx.next_ledger();

    // Neither wallet tokens nor later deposits add weight.
    fx.mint().mint(&fx.users[0], &500);
    fx.deposit(&fx.users[1], 500);
    assert_eq!(dao.get_snapshot_balance(&id, &fx.users[0]), BAL);
    assert_eq!(dao.get_voting_power_at(&id, &fx.users[1]), BAL);
    assert_eq!(dao.get_voting_power(&fx.users[1]), BAL + 500);

    dao.vote(&id, &fx.users[0], &true);
    dao.vote(&id, &fx.users[1], &false);
    let p = dao.get_proposal(&id);
    assert_eq!((p.for_votes, p.against_votes), (BAL, BAL));
    assert_eq!(dao.get_vote_receipt(&id, &fx.users[0]).weight, BAL);
}

/// The sequence from the review of #1028: A records its tokens, B records the
/// same tokens, B votes and hands them back, then A votes too.
#[test]
fn tokens_passed_between_accounts_are_counted_once() {
    let fx = Fx::new();
    let dao = fx.dao();
    let (a, b) = (Address::generate(&fx.env), Address::generate(&fx.env));
    fx.deposit(&a, BAL);
    fx.next_ledger();
    // To let B use the tokens, A has to give up its own weight.
    dao.withdraw_votes(&a, &BAL);
    fx.tokens().transfer(&a, &b, &BAL);
    dao.deposit_votes(&b, &BAL);
    fx.next_ledger();
    let id = fx.propose();
    fx.next_ledger();

    dao.vote(&id, &b, &true);
    dao.withdraw_votes(&b, &BAL);
    fx.tokens().transfer(&b, &a, &BAL);
    dao.deposit_votes(&a, &BAL);
    fx.next_ledger();
    assert_eq!(dao.get_voting_power_at(&id, &a), 0);
    assert_eq!(
        dao.try_vote(&id, &a, &true).unwrap_err().unwrap(),
        ForgeError::InvalidInput
    );
    assert_eq!(dao.get_proposal(&id).for_votes, BAL);
}

/// The same sequence with both holders delegating to one voter.
#[test]
fn tokens_passed_between_delegators_are_counted_once() {
    let fx = Fx::new();
    let dao = fx.dao();
    let (a, b) = (Address::generate(&fx.env), Address::generate(&fx.env));
    let (c, d) = (&fx.users[0], &fx.users[1]);
    dao.delegate(&a, c);
    dao.delegate(&b, d);
    fx.deposit(&a, BAL);
    fx.next_ledger();
    dao.withdraw_votes(&a, &BAL);
    fx.tokens().transfer(&a, &b, &BAL);
    dao.deposit_votes(&b, &BAL);
    fx.next_ledger();
    let id = fx.propose();
    fx.next_ledger();

    dao.vote(&id, d, &true);
    assert_eq!(dao.get_vote_receipt(&id, d).weight, 2 * BAL);
    dao.withdraw_votes(&b, &BAL);
    fx.tokens().transfer(&b, &a, &BAL);
    dao.deposit_votes(&a, &BAL);
    dao.vote(&id, c, &true);
    assert_eq!(dao.get_vote_receipt(&id, c).weight, BAL);
    // c, d and the one shared deposit: nothing counted twice.
    assert_eq!(dao.get_proposal(&id).for_votes, 3 * BAL);
}

#[test]
fn withdrawing_after_creation_keeps_weight_on_that_proposal_only() {
    let fx = Fx::new();
    let dao = fx.dao();
    let u = &fx.users[0];
    let id = fx.propose();
    fx.next_ledger();
    assert_eq!(dao.withdraw_votes(u, &BAL), 0);
    assert_eq!(fx.tokens().balance(u), BAL);
    dao.vote(&id, u, &true);
    assert_eq!(dao.get_vote_receipt(&id, u).weight, BAL);

    fx.next_ledger();
    let id2 = fx.propose();
    assert_eq!(dao.get_snapshot_balance(&id2, u), 0);
}

#[test]
fn deposits_are_validated_and_kept_apart_from_bonds() {
    let fx = Fx::new();
    let dao = fx.dao();
    let tc = fx.tokens();
    let u = &fx.users[0];
    let err = |r: Result<_, Result<ForgeError, InvokeError>>| -> ForgeError {
        let r: Result<(), _> = r;
        r.unwrap_err().unwrap()
    };
    for bad in [0, -1] {
        let r = dao.try_deposit_votes(u, &bad).map(|_| ());
        assert_eq!(err(r), ForgeError::InvalidInput);
        let r = dao.try_withdraw_votes(u, &bad).map(|_| ());
        assert_eq!(err(r), ForgeError::InvalidInput);
    }
    // The wallet is empty, so there is nothing to lock.
    let r = dao.try_deposit_votes(u, &1).map(|_| ());
    assert_eq!(err(r), ForgeError::TokenTransferFailed);

    // One bond is held in the same token; no holder can withdraw it.
    fx.propose();
    assert_eq!(dao.get_total_deposits(), 4 * BAL);
    assert_eq!(tc.balance(&fx.contract), 4 * BAL + 1);
    let r = dao.try_withdraw_votes(u, &(BAL + 1)).map(|_| ());
    assert_eq!(err(r), ForgeError::InsufficientFunds);
    for u in &fx.users {
        dao.withdraw_votes(u, &BAL);
        assert_eq!(dao.get_deposit(u), 0);
    }
    assert_eq!(dao.get_total_deposits(), 0);
    assert_eq!(tc.balance(&fx.contract), 1);
}

#[test]
fn deposits_need_an_initialized_token() {
    let env = Env::default();
    env.mock_all_auths();
    let contract = env.register(DaoGovernance, (&Address::generate(&env),));
    let dao = SorobanForgeDaoGovernanceClient::new(&env, &contract);
    let who = Address::generate(&env);
    assert_eq!(
        dao.try_deposit_votes(&who, &1).unwrap_err().unwrap(),
        ForgeError::NotInitialized
    );
    assert_eq!(
        dao.try_withdraw_votes(&who, &1).unwrap_err().unwrap(),
        ForgeError::NotInitialized
    );
    assert_eq!((dao.get_deposit(&who), dao.get_total_deposits()), (0, 0));
}

#[test]
fn no_deposit_before_creation_means_no_weight() {
    let fx = Fx::new();
    let dao = fx.dao();
    let late = Address::generate(&fx.env);
    let id = fx.propose();

    // A deposit in the proposal's own ledger is excluded.
    fx.deposit(&late, BAL);
    assert_eq!(dao.get_snapshot_balance(&id, &late), 0);
    assert_eq!(
        dao.try_vote(&id, &late, &true).unwrap_err().unwrap(),
        ForgeError::InvalidInput
    );
    // It counts for a proposal created in a later ledger.
    fx.next_ledger();
    assert_eq!(dao.get_snapshot_balance(&id, &late), 0);
    let id2 = fx.propose();
    assert_eq!(dao.get_snapshot_balance(&id2, &late), BAL);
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
    fx.deposit(a, 1_000);
    assert_eq!(dao.get_voting_power_at(&id, b), 2 * BAL);
    // The next proposal sees a's new deposit.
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
    assert_eq!(tc.balance(&fx.contract), 4 * BAL + 1);
    dao.vote(&id, b, &true);
    fx.env.ledger().set_timestamp(DURATION);
    dao.execute(&id);
    assert_eq!(dao.get_proposal(&id).state, ProposalState::Succeeded);
    dao.execute(&id);
    assert_eq!(dao.get_proposal(&id).state, ProposalState::Executed);
    assert_eq!(tc.balance(&fx.contract), 4 * BAL);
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
    dao.withdraw_votes(b, &BAL);
    dao.revise_vote(&id, b, &false);
    let p = dao.get_proposal(&id);
    assert_eq!((p.for_votes, p.against_votes), (0, 2 * BAL));
}

#[test]
fn proposal_without_a_snapshot_accepts_no_votes() {
    let fx = Fx::new();
    let dao = fx.dao();
    let id = fx.propose();
    fx.env.as_contract(&fx.contract, || {
        fx.env
            .storage()
            .persistent()
            .remove(&crate::DataKey::ProposalSnapshot(id));
    });
    assert_eq!(dao.get_snapshot_balance(&id, &fx.users[0]), 0);
    assert_eq!(
        dao.try_vote(&id, &fx.users[0], &true).unwrap_err().unwrap(),
        ForgeError::InvalidInput
    );
}

#[test]
fn checkpoint_history_is_bounded() {
    let fx = Fx::new();
    let dao = fx.dao();
    let u = &fx.users[0];
    for i in 0..(MAX_CHECKPOINTS + 4) {
        fx.next_ledger();
        fx.deposit(u, 1);
        // A second change in one ledger overwrites instead of growing history.
        if i == 0 {
            fx.deposit(u, 1);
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
    assert_eq!(dao.get_deposit(u), BAL + i128::from(MAX_CHECKPOINTS) + 5);
}

#[test]
fn snapshot_and_deposit_events_are_emitted() {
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

    let u = &fx.users[0];
    let last_events = || {
        fx.env
            .events()
            .all()
            .filter_by_contract(&fx.contract)
            .events()
            .to_vec()
    };
    dao.withdraw_votes(u, &30);
    assert_eq!(
        last_events(),
        [events::VotesWithdrawn {
            account: u.clone(),
            amount: 30,
            balance: BAL - 30,
        }
        .to_xdr(&fx.env, &fx.contract)]
    );
    dao.deposit_votes(u, &10);
    assert_eq!(
        last_events(),
        [events::VotesDeposited {
            account: u.clone(),
            amount: 10,
            balance: BAL - 20,
        }
        .to_xdr(&fx.env, &fx.contract)]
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

#[test]
fn deposit_and_withdraw_reject_the_wrong_signer() {
    let fx = Fx::new();
    let dao = fx.dao();
    let [a, _, c, _] = &fx.users;
    fx.mint().mint(a, &BAL);
    for fn_name in ["deposit_votes", "withdraw_votes"] {
        fx.env.mock_auths(&[MockAuth {
            address: c,
            invoke: &MockAuthInvoke {
                contract: &fx.contract,
                fn_name,
                args: (a, BAL).into_val(&fx.env),
                sub_invokes: &[],
            },
        }]);
        let result = if fn_name == "deposit_votes" {
            dao.try_deposit_votes(a, &BAL)
        } else {
            dao.try_withdraw_votes(a, &BAL)
        };
        assert!(matches!(result, Err(Err(InvokeError::Abort))));
    }
    assert_eq!(dao.get_deposit(a), BAL);
    assert_eq!(fx.tokens().balance(a), BAL);
}

#[derive(Clone, Debug)]
enum Op {
    Deposit(usize, i128),
    Withdraw(usize, i128),
    Transfer(usize, usize, i128),
    Delegate(usize, usize),
    Undelegate(usize),
    Vote(usize, usize, bool),
    Propose,
}

fn ops() -> impl Strategy<Value = std::vec::Vec<Op>> {
    prop::collection::vec(
        prop_oneof![
            (0..4usize, 0..4usize, 1i128..=BAL).prop_map(|(f, t, a)| Op::Transfer(f, t, a)),
            (0..4usize, 1i128..=BAL).prop_map(|(u, a)| Op::Deposit(u, a)),
            (0..4usize, 1i128..=BAL).prop_map(|(u, a)| Op::Withdraw(u, a)),
            (0..4usize, 0..4usize).prop_map(|(f, t)| Op::Delegate(f, t)),
            (0..4usize).prop_map(Op::Undelegate),
            (0..3usize, 0..4usize, any::<bool>()).prop_map(|(p, v, s)| Op::Vote(p, v, s)),
            Just(Op::Propose),
        ],
        10..=60,
    )
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 48,
        rng_seed: RngSeed::Fixed(1002),
        ..ProptestConfig::default()
    })]

    /// Under any mix of deposits, withdrawals, transfers, delegations and
    /// votes on any open proposal, no tokens are created and the total
    /// weight cast on a proposal never exceeds the supply, equals the
    /// sum of receipt weights, and each account's weight is spent at most once.
    #[test]
    fn cast_weight_never_exceeds_supply(steps in ops()) {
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
                Op::Deposit(u, a) => {
                    let _ = dao.try_deposit_votes(&fx.users[u], &a);
                }
                Op::Withdraw(u, a) => {
                    let _ = dao.try_withdraw_votes(&fx.users[u], &a);
                }
                Op::Delegate(f, t) => {
                    let _ = dao.try_delegate(&fx.users[f], &fx.users[t]);
                }
                Op::Undelegate(f) => {
                    dao.undelegate(&fx.users[f]);
                }
                Op::Vote(p, v, s) => {
                    let id = proposals[p % proposals.len()];
                    let _ = dao.try_vote(&id, &fx.users[v], &s);
                }
                Op::Propose => {
                    fx.next_ledger();
                    if proposals.len() < 3 {
                        proposals.push(fx.propose());
                    }
                }
            }
            let locked: i128 = fx.users.iter().map(|u| dao.get_deposit(u)).sum();
            let wallets: i128 = fx.users.iter().map(|u| tc.balance(u)).sum();
            prop_assert_eq!(locked, dao.get_total_deposits());
            prop_assert_eq!(locked + wallets, BAL * 4);
            prop_assert_eq!(tc.balance(&fx.contract), locked + proposals.len() as i128);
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
