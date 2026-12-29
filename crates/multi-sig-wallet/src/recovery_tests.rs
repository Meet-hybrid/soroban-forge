//! Tests for guardian-based time-locked recovery (issue #717).
//!
//! The matrix below is what the issue's acceptance criteria call out:
//!
//! - happy path (threshold-reached → delay elapses → execute swaps owner)
//! - cancellation during the delay
//! - execute one second before the delay fails; exactly at it succeeds
//! - a non-guardian cannot propose or approve
//! - duplicate approvals are rejected
//! - recovery survives alongside pending governance (owner-set is swapped
//!   but the existing tx id counter and records are untouched)

#![cfg(test)]

use super::*;
use soroban_forge_shared_utils::ForgeError;
use soroban_forge_test_utils::TestAccounts;
use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::{vec as svec, Env};

const DELAY: u64 = MIN_RECOVERY_DELAY_SECONDS;

fn setup_wallet(env: &Env) -> (SorobanForgeMultiSigWalletClient<'static>, TestAccounts) {
    env.mock_all_auths();
    let contract_id = env.register(
        MultiSigWallet,
        (&soroban_sdk::Vec::<soroban_sdk::Address>::new(env), &0_u32),
    );
    let client = SorobanForgeMultiSigWalletClient::new(env, &contract_id);
    let accounts = TestAccounts::generate(env);
    let owners = svec![
        env,
        accounts.user1.clone(),
        accounts.user2.clone(),
        accounts.user3.clone()
    ];
    client.initialize(&owners, &2_u32);
    (client, accounts)
}

fn install_guardians(
    env: &Env,
    client: &SorobanForgeMultiSigWalletClient<'static>,
    accounts: &TestAccounts,
) -> (Address, Address, Address) {
    let g1 = Address::generate(env);
    let g2 = Address::generate(env);
    let g3 = Address::generate(env);
    let approvers = svec![env, accounts.user1.clone(), accounts.user2.clone()];
    let guardians = svec![env, g1.clone(), g2.clone(), g3.clone()];
    client.set_guardians(&approvers, &guardians, &2_u32, &DELAY);
    (g1, g2, g3)
}

#[test]
fn happy_path_swaps_owner_after_delay() {
    let env = Env::default();
    let (client, accounts) = setup_wallet(&env);
    let (g1, g2, _g3) = install_guardians(&env, &client, &accounts);

    let new_owner = Address::generate(&env);
    client.propose_recovery(&g1, &accounts.user3, &new_owner);
    client.approve_recovery(&g2, &accounts.user3);

    let recovery = client.get_recovery(&accounts.user3).unwrap();
    let eta = recovery
        .executable_after
        .expect("delay started at threshold");

    env.ledger().set_timestamp(eta);
    client.execute_recovery(&accounts.user3);

    let owners = client.get_owners();
    assert!(!owners.contains(&accounts.user3));
    assert!(owners.contains(&new_owner));
    assert!(client.get_recovery(&accounts.user3).is_none());
}

#[test]
fn execute_one_second_before_delay_fails() {
    let env = Env::default();
    let (client, accounts) = setup_wallet(&env);
    let (g1, g2, _g3) = install_guardians(&env, &client, &accounts);

    let new_owner = Address::generate(&env);
    client.propose_recovery(&g1, &accounts.user3, &new_owner);
    client.approve_recovery(&g2, &accounts.user3);

    let eta = client
        .get_recovery(&accounts.user3)
        .unwrap()
        .executable_after
        .unwrap();

    env.ledger().set_timestamp(eta.saturating_sub(1));
    let err = client
        .try_execute_recovery(&accounts.user3)
        .err()
        .unwrap()
        .unwrap();
    assert_eq!(err, ForgeError::InvalidInput);
}

#[test]
fn owner_can_cancel_recovery() {
    let env = Env::default();
    let (client, accounts) = setup_wallet(&env);
    let (g1, _g2, _g3) = install_guardians(&env, &client, &accounts);

    let new_owner = Address::generate(&env);
    client.propose_recovery(&g1, &accounts.user3, &new_owner);

    client.cancel_recovery(&accounts.user1, &accounts.user3);
    assert!(client.get_recovery(&accounts.user3).is_none());
}

#[test]
fn non_guardian_cannot_propose() {
    let env = Env::default();
    let (client, accounts) = setup_wallet(&env);
    let _g = install_guardians(&env, &client, &accounts);

    let stranger = Address::generate(&env);
    let new_owner = Address::generate(&env);
    let err = client
        .try_propose_recovery(&stranger, &accounts.user3, &new_owner)
        .err()
        .unwrap()
        .unwrap();
    assert_eq!(err, ForgeError::Unauthorized);
}

#[test]
fn duplicate_approval_rejected() {
    let env = Env::default();
    let (client, accounts) = setup_wallet(&env);
    let (g1, _g2, _g3) = install_guardians(&env, &client, &accounts);

    let new_owner = Address::generate(&env);
    client.propose_recovery(&g1, &accounts.user3, &new_owner);
    let err = client
        .try_approve_recovery(&g1, &accounts.user3)
        .err()
        .unwrap()
        .unwrap();
    assert_eq!(err, ForgeError::Unauthorized);
}

#[test]
fn cannot_run_while_paused() {
    let env = Env::default();
    let (client, accounts) = setup_wallet(&env);
    let (g1, _g2, _g3) = install_guardians(&env, &client, &accounts);

    let approvers = svec![&env, accounts.user1.clone(), accounts.user2.clone()];
    client.pause_wallet(&approvers);

    let new_owner = Address::generate(&env);
    let err = client
        .try_propose_recovery(&g1, &accounts.user3, &new_owner)
        .err()
        .unwrap()
        .unwrap();
    assert_eq!(err, ForgeError::Unauthorized);
}

#[test]
fn recovery_scrubs_the_replaced_owners_confirmations() {
    let env = Env::default();
    let (client, accounts) = setup_wallet(&env);
    let (g1, g2, _g3) = install_guardians(&env, &client, &accounts);

    // The owner being replaced has confirmed a pending transaction.
    let target = Address::generate(&env);
    let payload = soroban_sdk::Bytes::from_slice(&env, &[1, 2, 3]);
    let tx_id = client.submit(&accounts.user1, &target, &payload, &None);
    client.confirm(&tx_id, &accounts.user3);
    assert!(client.get_confirmations(&tx_id).contains(&accounts.user3));

    let new_owner = Address::generate(&env);
    client.propose_recovery(&g1, &accounts.user3, &new_owner);
    client.approve_recovery(&g2, &accounts.user3);
    let eta = client
        .get_recovery(&accounts.user3)
        .unwrap()
        .executable_after
        .unwrap();
    env.ledger().set_timestamp(eta);
    client.execute_recovery(&accounts.user3);

    // A recovered (possibly stolen) key's signature no longer counts.
    assert!(!client.get_confirmations(&tx_id).contains(&accounts.user3));
}

#[test]
fn a_guardian_cannot_reset_an_active_proposal() {
    let env = Env::default();
    let (client, accounts) = setup_wallet(&env);
    let (g1, g2, g3) = install_guardians(&env, &client, &accounts);

    let new_owner = Address::generate(&env);
    client.propose_recovery(&g1, &accounts.user3, &new_owner);
    client.approve_recovery(&g2, &accounts.user3);

    let other = Address::generate(&env);
    let err = client
        .try_propose_recovery(&g3, &accounts.user3, &other)
        .err()
        .unwrap()
        .unwrap();
    assert_eq!(err, ForgeError::InvalidInput);
    let recovery = client.get_recovery(&accounts.user3).unwrap();
    assert_eq!(recovery.new_owner, new_owner);
    assert_eq!(recovery.approvals.len(), 2);

    // After an owner cancels, a new proposal is allowed.
    client.cancel_recovery(&accounts.user1, &accounts.user3);
    client.propose_recovery(&g3, &accounts.user3, &other);
}

#[test]
fn removed_guardians_approvals_stop_counting() {
    let env = Env::default();
    let (client, accounts) = setup_wallet(&env);
    let (g1, g2, g3) = install_guardians(&env, &client, &accounts);

    let new_owner = Address::generate(&env);
    client.propose_recovery(&g1, &accounts.user3, &new_owner);
    client.approve_recovery(&g2, &accounts.user3);
    let eta = client
        .get_recovery(&accounts.user3)
        .unwrap()
        .executable_after
        .unwrap();

    // The owners distrust g1 and g2 and replace the guardian set.
    let g4 = Address::generate(&env);
    let approvers = svec![&env, accounts.user1.clone(), accounts.user2.clone()];
    client.set_guardians(
        &approvers,
        &svec![&env, g3.clone(), g4.clone()],
        &2_u32,
        &DELAY,
    );

    env.ledger().set_timestamp(eta);
    let err = client
        .try_execute_recovery(&accounts.user3)
        .err()
        .unwrap()
        .unwrap();
    assert_eq!(err, ForgeError::InvalidInput);
    assert!(client.get_owners().contains(&accounts.user3));
}

#[test]
fn raised_guardian_threshold_applies_to_pending_recoveries() {
    let env = Env::default();
    let (client, accounts) = setup_wallet(&env);
    let (g1, g2, g3) = install_guardians(&env, &client, &accounts);

    let new_owner = Address::generate(&env);
    client.propose_recovery(&g1, &accounts.user3, &new_owner);
    client.approve_recovery(&g2, &accounts.user3);
    let eta = client
        .get_recovery(&accounts.user3)
        .unwrap()
        .executable_after
        .unwrap();

    let approvers = svec![&env, accounts.user1.clone(), accounts.user2.clone()];
    client.set_guardians(
        &approvers,
        &svec![&env, g1.clone(), g2.clone(), g3.clone()],
        &3_u32,
        &DELAY,
    );

    env.ledger().set_timestamp(eta);
    let err = client
        .try_execute_recovery(&accounts.user3)
        .err()
        .unwrap()
        .unwrap();
    assert_eq!(err, ForgeError::InvalidInput);

    // The third guardian's approval meets the new threshold.
    client.approve_recovery(&g3, &accounts.user3);
    client.execute_recovery(&accounts.user3);
    assert!(client.get_owners().contains(&new_owner));
}
