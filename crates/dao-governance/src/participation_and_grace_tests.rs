//! Abstain votes (#837), minimum proposer voting power (#838), vote reason
//! hashes (#839) and the execution grace period (#840).

use crate::{
    BondState, DaoGovernance, DataKey, ProposalState, SorobanForgeDaoGovernanceClient, VoteReceipt,
};
use soroban_forge_shared_utils::ForgeError;
use soroban_forge_test_utils::{MockTarget, TestAccounts};
use soroban_sdk::testutils::{Address as _, Events as _, Ledger as _};
use soroban_sdk::token::{Client as TokenClient, StellarAssetClient};
use soroban_sdk::{Address, Bytes, BytesN, Env, Vec};

const START: u64 = 1_000_000;
const DURATION: u64 = 86_400;
const BOND: i128 = 100;
const FUNDS: i128 = 10_000;
const GRACE: u64 = 500;

struct Dao {
    env: Env,
    contract: Address,
    token: Address,
    target: Address,
    accounts: TestAccounts,
}

impl Dao {
    fn new() -> Self {
        let env = Env::default();
        env.mock_all_auths();
        env.ledger().set_timestamp(START);
        let token = env
            .register_stellar_asset_contract_v2(Address::generate(&env))
            .address();
        let contract = env.register(DaoGovernance, (&Address::generate(&env),));
        let target = env.register(MockTarget, ());
        let accounts = TestAccounts::generate(&env);
        let dao = Self {
            env,
            contract,
            token,
            target,
            accounts,
        };
        dao.client().initialize(&dao.token);
        dao.client()
            .configure_bond(&dao.token, &BOND, &dao.accounts.deployer);
        for who in [
            &dao.accounts.user1,
            &dao.accounts.user2,
            &dao.accounts.user3,
        ] {
            StellarAssetClient::new(&dao.env, &dao.token).mint(who, &FUNDS);
            crate::vote_fixtures::lock_votes(&dao.client(), who);
        }
        // Checkpoints only count for proposals created in a later ledger.
        dao.env.ledger().with_mut(|l| l.sequence_number += 1);
        dao
    }

    fn client(&self) -> SorobanForgeDaoGovernanceClient<'_> {
        SorobanForgeDaoGovernanceClient::new(&self.env, &self.contract)
    }

    fn balance(&self, who: &Address) -> i128 {
        TokenClient::new(&self.env, &self.token).balance(who)
    }

    fn payload(&self) -> Bytes {
        Bytes::from_array(&self.env, &[0xC0, 0xDE])
    }

    fn propose(&self) -> u64 {
        self.client().propose(
            &self.accounts.user1,
            &self.target,
            &self.payload(),
            &DURATION,
            &Vec::new(&self.env),
            &None,
        )
    }

    fn try_propose(&self) -> Result<u64, ForgeError> {
        match self.client().try_propose(
            &self.accounts.user1,
            &self.target,
            &self.payload(),
            &DURATION,
            &Vec::new(&self.env),
            &None,
        ) {
            Ok(id) => Ok(id.unwrap()),
            Err(err) => Err(err.unwrap()),
        }
    }

    fn end_voting(&self) {
        self.env.ledger().set_timestamp(START + DURATION);
    }

    fn receipt(&self, id: u64, voter: &Address) -> VoteReceipt {
        self.env.as_contract(&self.contract, || {
            self.env
                .storage()
                .persistent()
                .get(&DataKey::VoteReceipt(id, voter.clone()))
                .unwrap()
        })
    }

    /// A succeeded proposal created under a grace period of `grace` seconds.
    fn succeeded(&self, grace: u64) -> u64 {
        self.client().set_execution_grace_period(&grace);
        let id = self.propose();
        self.client().vote(&id, &self.accounts.user2, &true);
        self.end_voting();
        self.client().execute(&id);
        assert_eq!(
            self.client().get_proposal(&id).state,
            ProposalState::Succeeded
        );
        id
    }
}

// --- #837: abstain votes ---------------------------------------------------

#[test]
fn abstain_only_participation_does_not_pass_a_proposal() {
    let dao = Dao::new();
    dao.client().set_governance_policy(&0, &FUNDS, &DURATION);
    let id = dao.propose();
    dao.client().vote_abstain(&id, &dao.accounts.user2);
    assert_eq!(dao.client().get_abstain_votes(&id), FUNDS);
    let proposal = dao.client().get_proposal(&id);
    assert_eq!((proposal.for_votes, proposal.against_votes), (0, 0));

    dao.end_voting();
    dao.client().execute(&id);
    assert_eq!(
        dao.client().get_proposal(&id).state,
        ProposalState::Defeated
    );
}

#[test]
fn abstain_weight_meets_participation_without_diluting_quorum() {
    // 10,000 for + 10,000 abstain. Participation needs both; a 100% quorum
    // passes only because abstains stay out of the basis-point check.
    let dao = Dao::new();
    dao.client()
        .set_governance_policy(&10_000, &(2 * FUNDS), &DURATION);
    let passing = dao.propose();
    dao.client().vote(&passing, &dao.accounts.user2, &true);
    dao.client().vote_abstain(&passing, &dao.accounts.user3);
    let missing = dao.propose();
    dao.client().vote(&missing, &dao.accounts.user2, &true);

    dao.end_voting();
    dao.client().execute(&passing);
    dao.client().execute(&missing);
    assert_eq!(
        dao.client().get_proposal(&passing).state,
        ProposalState::Succeeded
    );
    assert_eq!(
        dao.client().get_proposal(&missing).state,
        ProposalState::Defeated
    );
}

#[test]
fn abstain_does_not_break_a_tie() {
    let dao = Dao::new();
    let voter = Address::generate(&dao.env);
    StellarAssetClient::new(&dao.env, &dao.token).mint(&voter, &FUNDS);
    crate::vote_fixtures::lock_votes(&dao.client(), &voter);
    dao.env.ledger().with_mut(|l| l.sequence_number += 1);
    let id = dao.propose();
    dao.client().vote(&id, &dao.accounts.user2, &true);
    dao.client().vote(&id, &dao.accounts.user3, &false);
    dao.client().vote_abstain(&id, &voter);
    dao.end_voting();
    dao.client().execute(&id);
    assert_eq!(
        dao.client().get_proposal(&id).state,
        ProposalState::Defeated
    );
}

#[test]
fn votes_revise_to_and_from_abstain() {
    let dao = Dao::new();
    let id = dao.propose();
    let voter = &dao.accounts.user2;
    dao.client().vote(&id, voter, &true);

    dao.client().revise_vote_abstain(&id, voter);
    assert_eq!(dao.client().get_proposal(&id).for_votes, 0);
    assert_eq!(dao.client().get_abstain_votes(&id), FUNDS);
    assert_eq!(dao.receipt(id, voter).support, None);
    assert_eq!(
        dao.client().try_revise_vote_abstain(&id, voter),
        Err(Ok(ForgeError::InvalidInput))
    );

    dao.client().revise_vote(&id, voter, &false);
    let proposal = dao.client().get_proposal(&id);
    assert_eq!((proposal.for_votes, proposal.against_votes), (0, FUNDS));
    assert_eq!(dao.client().get_abstain_votes(&id), 0);
    assert_eq!(dao.receipt(id, voter).support, Some(false));
}

#[test]
fn abstaining_counts_as_the_voters_only_vote() {
    let dao = Dao::new();
    let id = dao.propose();
    let voter = &dao.accounts.user2;
    dao.client().vote_abstain(&id, voter);
    assert_eq!(
        dao.client().try_vote(&id, voter, &true),
        Err(Ok(ForgeError::InvalidInput))
    );
    assert_eq!(
        dao.client().try_vote_abstain(&id, voter),
        Err(Ok(ForgeError::InvalidInput))
    );
    dao.end_voting();
    assert_eq!(
        dao.client().try_vote_abstain(&id, &dao.accounts.user3),
        Err(Ok(ForgeError::DeadlineReached))
    );
}

// --- #838: minimum proposer voting power -----------------------------------

#[test]
fn proposer_threshold_defaults_to_zero_and_checks_the_boundary() {
    let dao = Dao::new();
    assert_eq!(dao.client().get_min_proposer_voting_power(), 0);
    assert!(dao.try_propose().is_ok());

    // Only locked tokens count, so the bond payment does not lower it.
    let power = dao.client().get_deposit(&dao.accounts.user1);
    assert_eq!(power, FUNDS);
    dao.client().set_min_proposer_voting_power(&(power + 1));
    assert_eq!(
        dao.try_propose(),
        Err(ForgeError::InsufficientProposerPower)
    );
    dao.client().set_min_proposer_voting_power(&power);
    assert!(dao.try_propose().is_ok());
    assert_eq!(
        dao.client().try_set_min_proposer_voting_power(&-1),
        Err(Ok(ForgeError::InvalidInput))
    );
}

#[test]
fn proposer_threshold_counts_delegated_weight_and_covers_delayed_proposals() {
    let dao = Dao::new();
    dao.client().set_min_proposer_voting_power(&(FUNDS + 1));
    assert_eq!(
        dao.try_propose(),
        Err(ForgeError::InsufficientProposerPower)
    );
    assert_eq!(
        dao.client().try_propose_with_delay(
            &dao.accounts.user1,
            &dao.target,
            &dao.payload(),
            &10,
            &DURATION,
            &Vec::new(&dao.env),
            &None,
        ),
        Err(Ok(ForgeError::InsufficientProposerPower))
    );
    dao.client()
        .delegate(&dao.accounts.user2, &dao.accounts.user1);
    assert!(dao.try_propose().is_ok());
}

// --- #839: vote reason hashes ----------------------------------------------

#[test]
fn vote_reason_is_optional_replaceable_and_survives_revision() {
    let dao = Dao::new();
    let id = dao.propose();
    let voter = &dao.accounts.user2;
    let first = BytesN::from_array(&dao.env, &[1; 32]);
    let second = BytesN::from_array(&dao.env, &[2; 32]);
    assert_eq!(
        dao.client().try_set_vote_reason(&id, voter, &first),
        Err(Ok(ForgeError::InvalidInput))
    );

    dao.client().vote(&id, voter, &true);
    assert_eq!(dao.client().get_vote_reason(&id, voter), None);
    dao.client().set_vote_reason(&id, voter, &first);
    assert_eq!(dao.env.events().all().events().len(), 1);
    assert_eq!(dao.client().get_vote_reason(&id, voter), Some(first));
    dao.client().set_vote_reason(&id, voter, &second);

    dao.client().revise_vote(&id, voter, &false);
    let receipt = dao.receipt(id, voter);
    assert_eq!((receipt.support, receipt.weight), (Some(false), FUNDS));
    assert_eq!(dao.client().get_vote_reason(&id, voter), Some(second));
}

// --- #840: execution grace period ------------------------------------------

#[test]
fn execution_works_on_the_last_second_of_the_grace_period() {
    let dao = Dao::new();
    let id = dao.succeeded(GRACE);
    dao.env.ledger().set_timestamp(START + DURATION + GRACE);
    assert_eq!(
        dao.client().try_expire_proposal(&id),
        Err(Ok(ForgeError::InvalidInput))
    );
    dao.client().execute(&id);
    assert_eq!(
        dao.client().get_proposal(&id).state,
        ProposalState::Executed
    );
}

#[test]
fn expired_proposals_cannot_execute_and_their_bond_reaches_the_treasury() {
    let dao = Dao::new();
    let id = dao.succeeded(GRACE);
    dao.env.ledger().set_timestamp(START + DURATION + GRACE + 1);
    assert_eq!(
        dao.client().try_execute(&id),
        Err(Ok(ForgeError::ProposalExpired))
    );
    // The rejected call must not have touched the bond.
    assert_eq!(
        (dao.balance(&dao.contract) - dao.client().get_total_deposits()),
        BOND
    );
    assert_eq!(dao.client().get_proposal(&id).bond_state, BondState::Posted);

    dao.client().expire_proposal(&id);
    let proposal = dao.client().get_proposal(&id);
    assert_eq!(proposal.state, ProposalState::Expired);
    assert_eq!(proposal.bond_state, BondState::Forfeited);
    assert_eq!(
        (dao.balance(&dao.contract) - dao.client().get_total_deposits()),
        0
    );
    assert_eq!(dao.balance(&dao.accounts.deployer), BOND);
    for result in [
        dao.client().try_execute(&id),
        dao.client().try_expire_proposal(&id),
    ] {
        assert_eq!(result, Err(Ok(ForgeError::InvalidInput)));
    }
}

#[test]
fn proposals_never_expire_by_default() {
    let dao = Dao::new();
    assert_eq!(dao.client().get_execution_grace_period(), 0);
    let id = dao.succeeded(0);
    dao.env.ledger().set_timestamp(START + 100 * DURATION);
    assert_eq!(
        dao.client().try_expire_proposal(&id),
        Err(Ok(ForgeError::InvalidInput))
    );
    dao.client().execute(&id);
    assert_eq!(
        dao.client().get_proposal(&id).state,
        ProposalState::Executed
    );
}

// --- #847: open-proposal slots ---------------------------------------------

/// `user1` has one passed proposal and one still open, under a cap of two.
fn passed_and_open(dao: &Dao) -> u64 {
    let client = dao.client();
    client.set_execution_grace_period(&GRACE);
    client.set_guardian(&Some(dao.accounts.arbiter.clone()));
    client.set_max_open_proposals(&Some(2));
    let passed = dao.propose();
    dao.propose();
    assert_eq!(dao.try_propose(), Err(ForgeError::ProposerCooldown));

    client.vote(&passed, &dao.accounts.user2, &true);
    dao.end_voting();
    client.execute(&passed);
    assert_eq!(client.get_proposal(&passed).state, ProposalState::Succeeded);
    assert_eq!(client.get_active_proposal_count(&dao.accounts.user1), 1);
    passed
}

/// The passed proposal freed its slot already, so only one more fits.
fn assert_one_slot_left(dao: &Dao) {
    assert_eq!(
        dao.client().get_active_proposal_count(&dao.accounts.user1),
        1
    );
    assert!(dao.try_propose().is_ok());
    assert_eq!(dao.try_propose(), Err(ForgeError::ProposerCooldown));
}

#[test]
fn expiring_a_passed_proposal_does_not_free_a_second_slot() {
    let dao = Dao::new();
    let passed = passed_and_open(&dao);
    dao.env.ledger().set_timestamp(START + DURATION + GRACE + 1);
    dao.client().expire_proposal(&passed);
    assert_eq!(
        dao.client().get_proposal(&passed).state,
        ProposalState::Expired
    );
    assert_one_slot_left(&dao);
}

#[test]
fn vetoing_a_passed_proposal_does_not_free_a_second_slot() {
    let dao = Dao::new();
    let passed = passed_and_open(&dao);
    dao.client().veto_proposal(&passed);
    assert_eq!(
        dao.client().get_proposal(&passed).state,
        ProposalState::Vetoed
    );
    assert_one_slot_left(&dao);
}

#[test]
fn executing_a_passed_proposal_does_not_free_a_second_slot() {
    let dao = Dao::new();
    let passed = passed_and_open(&dao);
    dao.client().execute(&passed);
    assert_eq!(
        dao.client().get_proposal(&passed).state,
        ProposalState::Executed
    );
    assert_one_slot_left(&dao);
}
