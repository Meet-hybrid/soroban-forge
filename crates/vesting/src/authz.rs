//! Negative authorization tests for the vesting contract.
//!
//! The main unit suite (`tests.rs`) runs under `mock_all_auths`, which proves
//! the *call graph* of authorizations — who the contract asks to sign —
//! but never that a wrong signer or tampered arguments are rejected by the host.
//! This module covers the negative authorization domain across two layers:
//!
//! 1. **Enforce mode** (`mock_auths` / `set_auths`): each test arms
//!    authorization for exactly the signer(s) a scenario names and asserts
//!    that an unauthorized caller — or the correct signer signing over different
//!    arguments/schedule IDs — is rejected by the host (`InvokeError::Abort`),
//!    leaving lifecycle state, balances, and monotonic counters untouched.
//! 2. **Tree assertions** (`env.auths()` under `mock_all_auths`): pins the
//!    exact authorized-invocation tree the contract demands on creation and
//!    settlement claim paths.
//!
//! ## Host Mechanics (soroban-sdk 27.0.6)
//!
//! - `mock_auths` sets the invocation envelope and disables blanket mocking.
//!   Authorizations not matching a mocked auth fail and abort the transaction.
//! - `set_auths(&[])` is an empty envelope: every `require_auth` fails immediately.
//! - **Contract self-authorization is implicit**: the host auto-approves
//!   `require_auth` for the currently-executing contract during token payout.
//!   `env.auths()` records only the beneficiary's entrypoint frame with no
//!   sub-invocations, and a claim payout legitimately completes on the beneficiary's
//!   signature alone.

use crate::{SorobanForgeVestingClient, Tranche, Vesting, VestingStatus, VestingTranche};

extern crate std;
use soroban_sdk::testutils::{
    Address as _, AuthorizedFunction, AuthorizedInvocation, Ledger as _, MockAuth, MockAuthInvoke,
};
use soroban_sdk::token::{Client as TokenClient, StellarAssetClient};
use soroban_sdk::{Address, Env, IntoVal, InvokeError, Symbol};

const START: u64 = 1_000_000;
const CLIFF: u64 = 1_000;
const DURATION: u64 = 4_000;
const TOTAL: i128 = 10_000;

/// Fresh env with blanket mocking for setup only (minting, contract registration).
/// The tested call re-arms the authorization envelope explicitly.
macro_rules! setup {
    () => {{
        let env = Env::default();
        env.mock_all_auths();
        env.ledger().set_timestamp(START);

        let admin = Address::generate(&env);
        let sac = env.register_stellar_asset_contract_v2(admin);
        let token = sac.address();
        let token_admin = StellarAssetClient::new(&env, &token);
        let token_client = TokenClient::new(&env, &token);

        let contract_id = env.register(Vesting, (&Address::generate(&env),));
        let client = SorobanForgeVestingClient::new(&env, &contract_id);

        let accounts = soroban_forge_test_utils::TestAccounts::generate(&env);
        // The funder pays a schedule's total in at creation.
        token_admin.mint(&accounts.deployer, &TOTAL);

        (env, token, token_client, contract_id, client, accounts)
    }};
}

/// Assert that a `try_` call aborted on authorization failure at the host level.
macro_rules! assert_auth_abort {
    ($res:expr) => {
        assert!(
            matches!($res, Err(Err(InvokeError::Abort))),
            "expected auth abort, got {:?}",
            $res
        );
    };
}

// -----------------------------------------------------------------------
// create_schedule authorization & negative-auth tests
// -----------------------------------------------------------------------

#[test]
fn create_schedule_accepts_beneficiary_and_funder_signatures_with_matching_args() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let beneficiary = &accounts.user1;
    let funder = &accounts.deployer;
    let create_args: soroban_sdk::Vec<soroban_sdk::Val> =
        (funder, beneficiary, &token, TOTAL, CLIFF, DURATION).into_val(&env);
    let transfer_args: soroban_sdk::Vec<soroban_sdk::Val> =
        (funder, &contract_id, TOTAL).into_val(&env);
    let transfer = MockAuthInvoke {
        contract: &token,
        fn_name: "transfer",
        args: transfer_args,
        sub_invokes: &[],
    };

    env.mock_auths(&[
        MockAuth {
            address: beneficiary,
            invoke: &MockAuthInvoke {
                contract: &contract_id,
                fn_name: "create_schedule",
                args: create_args.clone(),
                sub_invokes: &[],
            },
        },
        MockAuth {
            address: funder,
            invoke: &MockAuthInvoke {
                contract: &contract_id,
                fn_name: "create_schedule",
                args: create_args,
                sub_invokes: core::slice::from_ref(&transfer),
            },
        },
    ]);

    let id = client
        .try_create_schedule(
            &accounts.deployer,
            beneficiary,
            &token,
            &TOTAL,
            &CLIFF,
            &DURATION,
        )
        .expect("outer ok")
        .expect("contract ok");
    assert_eq!(id, 1);
    assert_eq!(client.get_status(&id), VestingStatus::Locked);
    assert_eq!(tc.balance(funder), 0);
    assert_eq!(tc.balance(&contract_id), TOTAL);
}

#[test]
fn create_schedule_rejects_missing_funder_signature() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let beneficiary = &accounts.user1;
    let funder = &accounts.deployer;

    // Only the beneficiary signs: naming a funder must not be enough to
    // record a schedule or move the funder's tokens.
    env.mock_auths(&[MockAuth {
        address: beneficiary,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "create_schedule",
            args: (funder, beneficiary, &token, TOTAL, CLIFF, DURATION).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    let res = client.try_create_schedule(funder, beneficiary, &token, &TOTAL, &CLIFF, &DURATION);
    assert_auth_abort!(res);
    assert_eq!(tc.balance(funder), TOTAL);
    assert_eq!(tc.balance(&contract_id), 0);
}

#[test]
fn create_schedule_rejects_signature_from_non_beneficiary() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let beneficiary = &accounts.user1;
    let attacker = &accounts.user2;

    // Attacker signs, but beneficiary is named in the call
    env.mock_auths(&[MockAuth {
        address: attacker,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "create_schedule",
            args: (
                &accounts.deployer,
                beneficiary,
                &token,
                TOTAL,
                CLIFF,
                DURATION,
            )
                .into_val(&env),
            sub_invokes: &[],
        },
    }]);

    let res = client.try_create_schedule(
        &accounts.deployer,
        beneficiary,
        &token,
        &TOTAL,
        &CLIFF,
        &DURATION,
    );
    assert_auth_abort!(res);
}

#[test]
fn create_schedule_rejects_signature_over_different_amount() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let beneficiary = &accounts.user1;

    // Beneficiary signed for TOTAL, but transaction attempts TOTAL + 5000
    env.mock_auths(&[MockAuth {
        address: beneficiary,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "create_schedule",
            args: (
                &accounts.deployer,
                beneficiary,
                &token,
                TOTAL,
                CLIFF,
                DURATION,
            )
                .into_val(&env),
            sub_invokes: &[],
        },
    }]);

    let res = client.try_create_schedule(
        &accounts.deployer,
        beneficiary,
        &token,
        &(TOTAL + 5000),
        &CLIFF,
        &DURATION,
    );
    assert_auth_abort!(res);
}

#[test]
fn create_schedule_rejects_signature_over_different_cliff_or_duration() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let beneficiary = &accounts.user1;

    // Beneficiary signed for CLIFF=1000, DURATION=4000
    env.mock_auths(&[MockAuth {
        address: beneficiary,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "create_schedule",
            args: (
                &accounts.deployer,
                beneficiary,
                &token,
                TOTAL,
                CLIFF,
                DURATION,
            )
                .into_val(&env),
            sub_invokes: &[],
        },
    }]);

    // Attempted call alters duration to 2000
    let res = client.try_create_schedule(
        &accounts.deployer,
        beneficiary,
        &token,
        &TOTAL,
        &CLIFF,
        &2000u64,
    );
    assert_auth_abort!(res);
}

#[test]
fn create_schedule_rejects_signature_over_different_token() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let beneficiary = &accounts.user1;
    let other_token = &accounts.validator;

    // Beneficiary signed for token, but call uses other_token
    env.mock_auths(&[MockAuth {
        address: beneficiary,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "create_schedule",
            args: (
                &accounts.deployer,
                beneficiary,
                &token,
                TOTAL,
                CLIFF,
                DURATION,
            )
                .into_val(&env),
            sub_invokes: &[],
        },
    }]);

    let res = client.try_create_schedule(
        &accounts.deployer,
        beneficiary,
        other_token,
        &TOTAL,
        &CLIFF,
        &DURATION,
    );
    assert_auth_abort!(res);
}

#[test]
fn create_schedule_authorization_tree_has_beneficiary_and_funder_roots() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let beneficiary = &accounts.user1;

    let id = client.create_schedule(
        &accounts.deployer,
        beneficiary,
        &token,
        &TOTAL,
        &CLIFF,
        &DURATION,
    );

    assert_eq!(
        env.auths(),
        [
            (
                beneficiary.clone(),
                AuthorizedInvocation {
                    function: AuthorizedFunction::Contract((
                        contract_id.clone(),
                        Symbol::new(&env, "create_schedule"),
                        (
                            &accounts.deployer,
                            beneficiary,
                            &token,
                            TOTAL,
                            CLIFF,
                            DURATION
                        )
                            .into_val(&env),
                    )),
                    sub_invocations: std::vec![],
                },
            ),
            (
                accounts.deployer.clone(),
                AuthorizedInvocation {
                    function: AuthorizedFunction::Contract((
                        contract_id.clone(),
                        Symbol::new(&env, "create_schedule"),
                        (
                            &accounts.deployer,
                            beneficiary,
                            &token,
                            TOTAL,
                            CLIFF,
                            DURATION
                        )
                            .into_val(&env),
                    )),
                    sub_invocations: std::vec![AuthorizedInvocation {
                        function: AuthorizedFunction::Contract((
                            token.clone(),
                            Symbol::new(&env, "transfer"),
                            (&accounts.deployer, &contract_id, TOTAL).into_val(&env),
                        )),
                        sub_invocations: std::vec![],
                    }],
                },
            )
        ],
    );
    assert_eq!(id, 1);
}

// -----------------------------------------------------------------------
// claim authorization & negative-auth tests
// -----------------------------------------------------------------------

#[test]
fn claim_accepts_beneficiary_signature_alone() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let beneficiary = &accounts.user1;
    let id = client.create_schedule(
        &accounts.deployer,
        beneficiary,
        &token,
        &TOTAL,
        &CLIFF,
        &DURATION,
    );

    env.ledger().set_timestamp(START + DURATION);

    // Enforce mode: arm exact beneficiary claim authorization
    env.mock_auths(&[MockAuth {
        address: beneficiary,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "claim",
            args: (id,).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    let paid = client.try_claim(&id).expect("outer ok").expect("claim ok");
    assert_eq!(paid, TOTAL);
    assert_eq!(tc.balance(beneficiary), TOTAL);
    assert_eq!(tc.balance(&contract_id), 0);
    assert_eq!(client.get_status(&id), VestingStatus::Completed);
}

#[test]
fn claim_rejects_signature_from_non_beneficiary() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let beneficiary = &accounts.user1;
    let attacker = &accounts.user2;
    let id = client.create_schedule(
        &accounts.deployer,
        beneficiary,
        &token,
        &TOTAL,
        &CLIFF,
        &DURATION,
    );

    env.ledger().set_timestamp(START + DURATION);

    // Attacker attempts to claim beneficiary's schedule
    env.mock_auths(&[MockAuth {
        address: attacker,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "claim",
            args: (id,).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    let res = client.try_claim(&id);
    assert_auth_abort!(res);
    assert_eq!(tc.balance(beneficiary), 0);
    assert_eq!(tc.balance(&contract_id), TOTAL);
    assert_eq!(client.get_status(&id), VestingStatus::Vesting);
}

#[test]
fn claim_rejects_signature_replayed_for_different_schedule_id() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    // The second schedule needs its own funding.
    StellarAssetClient::new(&env, &token).mint(&accounts.deployer, &TOTAL);
    let beneficiary = &accounts.user1;
    let id1 = client.create_schedule(
        &accounts.deployer,
        beneficiary,
        &token,
        &TOTAL,
        &CLIFF,
        &DURATION,
    );
    let id2 = client.create_schedule(
        &accounts.deployer,
        beneficiary,
        &token,
        &TOTAL,
        &CLIFF,
        &DURATION,
    );

    env.ledger().set_timestamp(START + DURATION);

    // Signature armed specifically for id1
    env.mock_auths(&[MockAuth {
        address: beneficiary,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "claim",
            args: (id1,).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    // Attempting to use id1 auth on id2 must fail
    let res = client.try_claim(&id2);
    assert_auth_abort!(res);
    assert_eq!(tc.balance(beneficiary), 0);
}

#[test]
fn claim_authorization_tree_is_beneficiary_root_entrypoint() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let beneficiary = &accounts.user1;
    let id = client.create_schedule(
        &accounts.deployer,
        beneficiary,
        &token,
        &TOTAL,
        &CLIFF,
        &DURATION,
    );

    env.ledger().set_timestamp(START + DURATION);
    client.claim(&id);

    // Contract self-authorization is implicit in the Soroban host; the recorded
    // tree contains the beneficiary's entrypoint frame only with 0 sub-invocations.
    assert_eq!(
        env.auths(),
        [(
            beneficiary.clone(),
            AuthorizedInvocation {
                function: AuthorizedFunction::Contract((
                    contract_id.clone(),
                    Symbol::new(&env, "claim"),
                    (id,).into_val(&env),
                )),
                sub_invocations: std::vec![],
            },
        )],
    );
}

// -----------------------------------------------------------------------
// revoke authorization & negative-auth tests (issue #67)
// -----------------------------------------------------------------------

#[test]
fn revoke_accepts_funder_signature_alone() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let funder = &accounts.deployer;
    let beneficiary = &accounts.user1;
    let id = client.create_schedule(funder, beneficiary, &token, &TOTAL, &CLIFF, &DURATION);

    env.ledger().set_timestamp(START + DURATION / 2);

    // Enforce mode: arm exactly the funder's revoke authorization.
    env.mock_auths(&[MockAuth {
        address: funder,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "revoke",
            args: (id,).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    client
        .try_revoke(&id)
        .expect("outer ok")
        .expect("revoke ok");
    assert_eq!(client.get_status(&id), VestingStatus::Revoked);
}

#[test]
fn revoke_rejects_signature_from_non_funder() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let funder = &accounts.deployer;
    let beneficiary = &accounts.user1;
    let attacker = &accounts.user2;
    let id = client.create_schedule(funder, beneficiary, &token, &TOTAL, &CLIFF, &DURATION);

    env.ledger().set_timestamp(START + DURATION / 2);

    // A third party signs the revoke attempt; the funder does not.
    env.mock_auths(&[MockAuth {
        address: attacker,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "revoke",
            args: (id,).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    let res = client.try_revoke(&id);
    assert_auth_abort!(res);
    // The schedule is untouched: still Vesting, nothing frozen.
    assert_eq!(client.get_status(&id), VestingStatus::Vesting);
    assert_eq!(client.get_schedule(&id).revoked_vested, None);
}

#[test]
fn revoke_rejects_signature_from_beneficiary() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let funder = &accounts.deployer;
    let beneficiary = &accounts.user1;
    let id = client.create_schedule(funder, beneficiary, &token, &TOTAL, &CLIFF, &DURATION);

    env.ledger().set_timestamp(START + DURATION / 2);

    // The beneficiary cannot revoke their own grant, even with a valid
    // signature over the exact call.
    env.mock_auths(&[MockAuth {
        address: beneficiary,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "revoke",
            args: (id,).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    let res = client.try_revoke(&id);
    assert_auth_abort!(res);
    assert_eq!(client.get_status(&id), VestingStatus::Vesting);
    assert_eq!(client.get_schedule(&id).revoked_vested, None);
}

#[test]
fn revoke_rejects_signature_over_different_schedule_id() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    // The second schedule needs its own funding.
    StellarAssetClient::new(&env, &token).mint(&accounts.deployer, &TOTAL);
    let funder = &accounts.deployer;
    let beneficiary = &accounts.user1;
    let id1 = client.create_schedule(funder, beneficiary, &token, &TOTAL, &CLIFF, &DURATION);
    let id2 = client.create_schedule(funder, beneficiary, &token, &TOTAL, &CLIFF, &DURATION);

    env.ledger().set_timestamp(START + DURATION / 2);

    // Funder authorization armed specifically for id1.
    env.mock_auths(&[MockAuth {
        address: funder,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "revoke",
            args: (id1,).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    // Using id1's auth on id2 must fail.
    let res = client.try_revoke(&id2);
    assert_auth_abort!(res);
    assert_eq!(client.get_schedule(&id2).revoked_vested, None);
}

#[test]
fn revoke_authorization_tree_is_funder_root_entrypoint() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let funder = &accounts.deployer;
    let beneficiary = &accounts.user1;
    let id = client.create_schedule(funder, beneficiary, &token, &TOTAL, &CLIFF, &DURATION);

    env.ledger().set_timestamp(START + DURATION / 2);
    client.revoke(&id);

    // The recorded tree contains the funder's entrypoint frame only, with no
    // sub-invocations: revocation moves no tokens.
    assert_eq!(
        env.auths(),
        [(
            funder.clone(),
            AuthorizedInvocation {
                function: AuthorizedFunction::Contract((
                    contract_id.clone(),
                    Symbol::new(&env, "revoke"),
                    (id,).into_val(&env),
                )),
                sub_invocations: std::vec![],
            },
        )],
    );
}

#[test]
fn blank_envelope_aborts_revoke_and_preserves_schedule() {
    let (env, token, _tc, _contract_id, client, accounts) = setup!();
    let funder = &accounts.deployer;
    let beneficiary = &accounts.user1;
    let id = client.create_schedule(funder, beneficiary, &token, &TOTAL, &CLIFF, &DURATION);

    env.ledger().set_timestamp(START + DURATION / 2);

    // Empty envelope: every require_auth fails immediately.
    env.set_auths(&[]);

    let res = client.try_revoke(&id);
    assert_auth_abort!(res);
    assert_eq!(client.get_status(&id), VestingStatus::Vesting);
    assert_eq!(client.get_schedule(&id).revoked_vested, None);

    // Re-arming proves the id space and storage were left untouched.
    env.mock_all_auths();
    client.revoke(&id);
    assert_eq!(client.get_status(&id), VestingStatus::Revoked);
}

// -----------------------------------------------------------------------
// Blank envelope tests (no authorizations armed)
// -----------------------------------------------------------------------

#[test]
fn blank_envelope_aborts_create_schedule_and_writes_nothing() {
    let (env, token, _tc, _contract_id, client, accounts) = setup!();
    let beneficiary = &accounts.user1;

    // Empty envelope
    env.set_auths(&[]);

    let res = client.try_create_schedule(
        &accounts.deployer,
        beneficiary,
        &token,
        &TOTAL,
        &CLIFF,
        &DURATION,
    );
    assert_auth_abort!(res);

    // Re-arming proves no ID counter was consumed
    env.mock_all_auths();
    let id = client.create_schedule(
        &accounts.deployer,
        beneficiary,
        &token,
        &TOTAL,
        &CLIFF,
        &DURATION,
    );
    assert_eq!(id, 1);
}

#[test]
fn blank_envelope_aborts_claim_and_preserves_custody() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let beneficiary = &accounts.user1;
    let id = client.create_schedule(
        &accounts.deployer,
        beneficiary,
        &token,
        &TOTAL,
        &CLIFF,
        &DURATION,
    );

    env.ledger().set_timestamp(START + DURATION);

    // Blank envelope
    env.set_auths(&[]);

    let res = client.try_claim(&id);
    assert_auth_abort!(res);
    assert_eq!(tc.balance(beneficiary), 0);
    assert_eq!(tc.balance(&contract_id), TOTAL);
    assert_eq!(client.get_status(&id), VestingStatus::Vesting);
}

#[test]
fn reassignment_accepts_funder_signature_alone() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let funder = &accounts.deployer;
    let id = client.create_schedule(funder, &accounts.user1, &token, &TOTAL, &CLIFF, &DURATION);
    let new_beneficiary = &accounts.user2;

    env.mock_auths(&[MockAuth {
        address: funder,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "reassign_beneficiary",
            args: (id, new_beneficiary).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    client
        .try_reassign_beneficiary(&id, new_beneficiary)
        .expect("outer ok")
        .expect("reassignment ok");
    assert_eq!(client.get_schedule(&id).beneficiary, *new_beneficiary);
    assert_eq!(client.get_schedule(&id).reassignment_count, 1);
}

#[test]
fn reassignment_rejects_old_new_and_outsider_signatures() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let id = client.create_schedule(
        &accounts.deployer,
        &accounts.user1,
        &token,
        &TOTAL,
        &CLIFF,
        &DURATION,
    );
    let new_beneficiary = accounts.user2.clone();
    let outsider = Address::generate(&env);

    for caller in [accounts.user1.clone(), accounts.user2.clone(), outsider] {
        env.mock_auths(&[MockAuth {
            address: &caller,
            invoke: &MockAuthInvoke {
                contract: &contract_id,
                fn_name: "reassign_beneficiary",
                args: (id, &new_beneficiary).into_val(&env),
                sub_invokes: &[],
            },
        }]);

        let res = client.try_reassign_beneficiary(&id, &new_beneficiary);
        assert_auth_abort!(res);
        assert_eq!(client.get_schedule(&id).beneficiary, accounts.user1);
        assert_eq!(client.get_schedule(&id).reassignment_count, 0);
    }
}

#[test]
fn propose_reassignment_accepts_funder_signature_alone() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let funder = &accounts.deployer;
    let id = client.create_schedule(funder, &accounts.user1, &token, &TOTAL, &CLIFF, &DURATION);
    let new_beneficiary = &accounts.user2;

    env.mock_auths(&[MockAuth {
        address: funder,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "propose_reassignment",
            args: (id, new_beneficiary).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    client
        .try_propose_reassignment(&id, new_beneficiary)
        .expect("outer ok")
        .expect("propose ok");
    assert_eq!(
        client.pending_beneficiary(&id),
        Some(new_beneficiary.clone())
    );
}

#[test]
fn propose_reassignment_rejects_old_new_and_outsider_signatures() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let id = client.create_schedule(
        &accounts.deployer,
        &accounts.user1,
        &token,
        &TOTAL,
        &CLIFF,
        &DURATION,
    );
    let new_beneficiary = accounts.user2.clone();
    let outsider = Address::generate(&env);

    for caller in [accounts.user1.clone(), accounts.user2.clone(), outsider] {
        env.mock_auths(&[MockAuth {
            address: &caller,
            invoke: &MockAuthInvoke {
                contract: &contract_id,
                fn_name: "propose_reassignment",
                args: (id, &new_beneficiary).into_val(&env),
                sub_invokes: &[],
            },
        }]);

        let res = client.try_propose_reassignment(&id, &new_beneficiary);
        assert_auth_abort!(res);
        assert_eq!(client.pending_beneficiary(&id), None);
    }
}

#[test]
fn accept_reassignment_accepts_pending_beneficiary_alone() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let funder = &accounts.deployer;
    let id = client.create_schedule(funder, &accounts.user1, &token, &TOTAL, &CLIFF, &DURATION);
    let new_beneficiary = &accounts.user2;

    client.propose_reassignment(&id, new_beneficiary);

    env.mock_auths(&[MockAuth {
        address: new_beneficiary,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "accept_reassignment",
            args: (id,).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    client
        .try_accept_reassignment(&id)
        .expect("outer ok")
        .expect("accept ok");
    assert_eq!(client.get_schedule(&id).beneficiary, *new_beneficiary);
    assert_eq!(client.pending_beneficiary(&id), None);
}

#[test]
fn accept_reassignment_rejects_old_funder_and_outsider_signatures() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let funder = &accounts.deployer;
    let id = client.create_schedule(funder, &accounts.user1, &token, &TOTAL, &CLIFF, &DURATION);
    let new_beneficiary = &accounts.user2;

    client.propose_reassignment(&id, new_beneficiary);
    let outsider = Address::generate(&env);

    for caller in [accounts.deployer.clone(), accounts.user1.clone(), outsider] {
        env.mock_auths(&[MockAuth {
            address: &caller,
            invoke: &MockAuthInvoke {
                contract: &contract_id,
                fn_name: "accept_reassignment",
                args: (id,).into_val(&env),
                sub_invokes: &[],
            },
        }]);

        let res = client.try_accept_reassignment(&id);
        assert_auth_abort!(res);
        assert_eq!(client.get_schedule(&id).beneficiary, accounts.user1);
        assert_eq!(
            client.pending_beneficiary(&id),
            Some(new_beneficiary.clone())
        );
    }
}

#[test]
fn cancel_reassignment_accepts_funder_alone() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let funder = &accounts.deployer;
    let id = client.create_schedule(funder, &accounts.user1, &token, &TOTAL, &CLIFF, &DURATION);
    let new_beneficiary = &accounts.user2;

    client.propose_reassignment(&id, new_beneficiary);

    env.mock_auths(&[MockAuth {
        address: funder,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "cancel_reassignment",
            args: (id,).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    client
        .try_cancel_reassignment(&id)
        .expect("outer ok")
        .expect("cancel ok");
    assert_eq!(client.pending_beneficiary(&id), None);
}

#[test]
fn cancel_reassignment_rejects_pending_old_and_outsider() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let funder = &accounts.deployer;
    let id = client.create_schedule(funder, &accounts.user1, &token, &TOTAL, &CLIFF, &DURATION);
    let new_beneficiary = &accounts.user2;

    client.propose_reassignment(&id, new_beneficiary);
    let outsider = Address::generate(&env);

    for caller in [accounts.user1.clone(), accounts.user2.clone(), outsider] {
        env.mock_auths(&[MockAuth {
            address: &caller,
            invoke: &MockAuthInvoke {
                contract: &contract_id,
                fn_name: "cancel_reassignment",
                args: (id,).into_val(&env),
                sub_invokes: &[],
            },
        }]);

        let res = client.try_cancel_reassignment(&id);
        assert_auth_abort!(res);
        assert_eq!(
            client.pending_beneficiary(&id),
            Some(new_beneficiary.clone())
        );
    }
}

// -----------------------------------------------------------------------
//  Issue #609 Authorization Matrix Expansion
// -----------------------------------------------------------------------

#[test]
fn revoke_rejects_signature_replayed_for_unrelated_schedule_id() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    // The second schedule needs its own funding.
    StellarAssetClient::new(&env, &token).mint(&accounts.deployer, &TOTAL);
    let funder = &accounts.deployer;
    let beneficiary = &accounts.user1;
    let id1 = client.create_schedule(funder, beneficiary, &token, &TOTAL, &CLIFF, &DURATION);
    let id2 = client.create_schedule(funder, beneficiary, &token, &TOTAL, &CLIFF, &DURATION);

    env.ledger().set_timestamp(START + DURATION / 2);

    // Funder signs revoke exclusively for id1
    env.mock_auths(&[MockAuth {
        address: funder,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "revoke",
            args: (id1,).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    // Attempting to use id1's revocation signature on id2 must abort and preserve state
    let res = client.try_revoke(&id2);
    assert_auth_abort!(res);
    assert_eq!(client.get_status(&id2), VestingStatus::Vesting);
    assert_eq!(client.get_schedule(&id2).revoked_vested, None);
}

#[test]
fn cancel_schedule_rejects_unrelated_third_party_revocation_attempt() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let funder = &accounts.deployer;
    let beneficiary = &accounts.user1;
    let stranger = &accounts.validator; // Unrelated account
    let id = client.create_schedule(funder, beneficiary, &token, &TOTAL, &CLIFF, &DURATION);

    env.ledger().set_timestamp(START + DURATION / 2);

    // Stranger attempts to sign revocation
    env.mock_auths(&[MockAuth {
        address: stranger,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "revoke",
            args: (id,).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    let res = client.try_revoke(&id);
    assert_auth_abort!(res);
    // State preservation: schedule remains intact and vesting
    assert_eq!(client.get_status(&id), VestingStatus::Vesting);
    assert_eq!(client.get_schedule(&id).revoked_vested, None);
}

#[test]
fn create_schedule_rejects_funder_signer_mismatch() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let declared_funder = &accounts.deployer;
    let actual_signer = &accounts.user2;
    let beneficiary = &accounts.user1;

    // Actual signer does not match the funder argument passed to create_schedule
    env.mock_auths(&[MockAuth {
        address: actual_signer,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "create_schedule",
            args: (declared_funder, beneficiary, &token, TOTAL, CLIFF, DURATION).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    let res = client.try_create_schedule(
        declared_funder,
        beneficiary,
        &token,
        &TOTAL,
        &CLIFF,
        &DURATION,
    );
    assert_auth_abort!(res);
}

// -----------------------------------------------------------------------
// refund_revoked authorization & negative-auth tests
// -----------------------------------------------------------------------

#[test]
fn refund_revoked_accepts_funder_signature_alone() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let funder = &accounts.deployer;
    let id = client.create_schedule(funder, &accounts.user1, &token, &TOTAL, &CLIFF, &DURATION);
    client.revoke(&id);

    env.mock_auths(&[MockAuth {
        address: funder,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "refund_revoked",
            args: (id,).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    let refunded = client
        .try_refund_revoked(&id)
        .expect("outer ok")
        .expect("refund ok");
    assert_eq!(refunded, TOTAL);
    assert_eq!(tc.balance(funder), TOTAL);
    assert_eq!(tc.balance(&contract_id), 0);
}

#[test]
fn refund_revoked_rejects_signature_from_non_funder() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let funder = &accounts.deployer;
    let beneficiary = &accounts.user1;
    let id = client.create_schedule(funder, beneficiary, &token, &TOTAL, &CLIFF, &DURATION);
    client.revoke(&id);

    // Neither the beneficiary nor a third party may take the refund.
    for signer in [beneficiary, &accounts.user2] {
        env.mock_auths(&[MockAuth {
            address: signer,
            invoke: &MockAuthInvoke {
                contract: &contract_id,
                fn_name: "refund_revoked",
                args: (id,).into_val(&env),
                sub_invokes: &[],
            },
        }]);

        let res = client.try_refund_revoked(&id);
        assert_auth_abort!(res);
        assert_eq!(tc.balance(funder), 0);
        assert_eq!(tc.balance(signer), 0);
        assert_eq!(tc.balance(&contract_id), TOTAL);
    }

    // Nothing was recorded: the funder can still take the full refund.
    env.mock_all_auths();
    assert_eq!(client.refund_revoked(&id), TOTAL);
}

// -----------------------------------------------------------------------
// revoke_tranche_schedule authorization & negative-auth tests
// -----------------------------------------------------------------------

fn create_tranche_for_authz(
    env: &Env,
    client: &SorobanForgeVestingClient<'_>,
    funder: &Address,
    beneficiary: &Address,
    token: &Address,
) -> u64 {
    let tranches = soroban_sdk::Vec::from_array(
        env,
        [
            Tranche {
                unlock_at: 1_000,
                amount: 2_000,
            },
            Tranche {
                unlock_at: 3_000,
                amount: 8_000,
            },
        ],
    );
    client.create_tranche_schedule(funder, beneficiary, token, &tranches)
}

#[test]
fn revoke_tranche_schedule_accepts_funder_signature_alone() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let funder = &accounts.deployer;
    let beneficiary = &accounts.user1;
    let id = create_tranche_for_authz(&env, &client, funder, beneficiary, &token);

    env.ledger().set_timestamp(START + 2_000);
    env.mock_auths(&[MockAuth {
        address: funder,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "revoke_tranche_schedule",
            args: (id,).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    let refunded = client
        .try_revoke_tranche_schedule(&id)
        .expect("outer ok")
        .expect("revoke ok");
    assert_eq!(refunded, 8_000);
    assert_eq!(tc.balance(funder), 8_000);
    assert_eq!(tc.balance(&contract_id), 2_000);
    assert_eq!(client.get_status(&id), VestingStatus::Revoked);
    assert_eq!(client.get_tranche_schedule(&id).refunded_amount, 8_000);
}

#[test]
fn revoke_tranche_schedule_rejects_beneficiary_and_outsider_signatures() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let funder = &accounts.deployer;
    let beneficiary = &accounts.user1;
    let id = create_tranche_for_authz(&env, &client, funder, beneficiary, &token);

    env.ledger().set_timestamp(START + 2_000);
    for signer in [beneficiary, &accounts.user2] {
        env.mock_auths(&[MockAuth {
            address: signer,
            invoke: &MockAuthInvoke {
                contract: &contract_id,
                fn_name: "revoke_tranche_schedule",
                args: (id,).into_val(&env),
                sub_invokes: &[],
            },
        }]);

        let res = client.try_revoke_tranche_schedule(&id);
        assert_auth_abort!(res);
        assert_eq!(client.get_status(&id), VestingStatus::Vesting);
        assert_eq!(client.get_tranche_schedule(&id).revoked_unlocked, None);
        assert_eq!(client.get_tranche_schedule(&id).refunded_amount, 0);
        assert_eq!(tc.balance(funder), 0);
        assert_eq!(tc.balance(&contract_id), TOTAL);
    }
}

#[test]
fn revoke_tranche_schedule_rejects_signature_over_different_schedule_id() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    // The second schedule needs its own funding.
    StellarAssetClient::new(&env, &token).mint(&accounts.deployer, &TOTAL);
    let funder = &accounts.deployer;
    let beneficiary = &accounts.user1;
    let id1 = create_tranche_for_authz(&env, &client, funder, beneficiary, &token);
    let id2 = create_tranche_for_authz(&env, &client, funder, beneficiary, &token);

    env.ledger().set_timestamp(START + 2_000);
    env.mock_auths(&[MockAuth {
        address: funder,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "revoke_tranche_schedule",
            args: (id1,).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    let res = client.try_revoke_tranche_schedule(&id2);
    assert_auth_abort!(res);
    assert_eq!(client.get_tranche_schedule(&id2).revoked_unlocked, None);
    assert_eq!(tc.balance(funder), 0);
}

#[test]
fn blank_envelope_aborts_revoke_tranche_schedule_and_preserves_state() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let funder = &accounts.deployer;
    let beneficiary = &accounts.user1;
    let id = create_tranche_for_authz(&env, &client, funder, beneficiary, &token);

    env.ledger().set_timestamp(START + 2_000);
    env.set_auths(&[]);

    let res = client.try_revoke_tranche_schedule(&id);
    assert_auth_abort!(res);
    assert_eq!(client.get_status(&id), VestingStatus::Vesting);
    assert_eq!(client.get_tranche_schedule(&id).refunded_amount, 0);
    assert_eq!(tc.balance(&contract_id), TOTAL);
}

#[test]
fn revoke_tranche_schedule_authorization_tree_is_funder_root_entrypoint() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let funder = &accounts.deployer;
    let beneficiary = &accounts.user1;
    let id = create_tranche_for_authz(&env, &client, funder, beneficiary, &token);

    env.ledger().set_timestamp(START + 2_000);
    client.revoke_tranche_schedule(&id);

    assert_eq!(
        env.auths(),
        [(
            funder.clone(),
            AuthorizedInvocation {
                function: AuthorizedFunction::Contract((
                    contract_id.clone(),
                    Symbol::new(&env, "revoke_tranche_schedule"),
                    (id,).into_val(&env),
                )),
                sub_invocations: std::vec![],
            },
        )],
    );
}

// -----------------------------------------------------------------------
// Cliffed-tranche vesting authorization & negative-auth tests (issue #1005)
// -----------------------------------------------------------------------

fn cliffed_for_authz(env: &Env) -> soroban_sdk::Vec<VestingTranche> {
    soroban_sdk::Vec::from_array(
        env,
        [
            VestingTranche {
                amount: 2_000,
                cliff: 0,
                duration: 1_000,
            },
            VestingTranche {
                amount: 8_000,
                cliff: 500,
                duration: 2_000,
            },
        ],
    )
}

fn create_cliffed_for_authz(
    env: &Env,
    client: &SorobanForgeVestingClient<'_>,
    funder: &Address,
    beneficiary: &Address,
    token: &Address,
) -> u64 {
    client.create_tranche_vesting_schedule(funder, beneficiary, token, &cliffed_for_authz(env))
}

#[test]
fn create_tranche_vesting_schedule_rejects_missing_or_wrong_signers() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let funder = &accounts.deployer;
    let beneficiary = &accounts.user1;
    let tranches = cliffed_for_authz(&env);

    // Blank envelope: both creation signatures are required.
    env.set_auths(&[]);
    assert_auth_abort!(client.try_create_tranche_vesting_schedule(
        funder,
        beneficiary,
        &token,
        &tranches,
    ));
    assert_eq!(tc.balance(funder), TOTAL);
    assert_eq!(tc.balance(&contract_id), 0);
    assert_eq!(
        client
            .try_get_tranche_vesting_schedule(&1)
            .unwrap_err()
            .unwrap(),
        soroban_forge_shared_utils::ForgeError::NotFound
    );

    // Only the funder signs: the beneficiary's signature is still required.
    env.mock_auths(&[MockAuth {
        address: funder,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "create_tranche_vesting_schedule",
            args: (funder, beneficiary, &token, &tranches).into_val(&env),
            sub_invokes: &[],
        },
    }]);
    assert_auth_abort!(client.try_create_tranche_vesting_schedule(
        funder,
        beneficiary,
        &token,
        &tranches,
    ));
    assert_eq!(tc.balance(funder), TOTAL);
    assert_eq!(tc.balance(&contract_id), 0);

    // An outsider signing over the matching arguments is rejected.
    let outsider = &accounts.user2;
    env.mock_auths(&[MockAuth {
        address: outsider,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "create_tranche_vesting_schedule",
            args: (funder, beneficiary, &token, &tranches).into_val(&env),
            sub_invokes: &[],
        },
    }]);
    assert_auth_abort!(client.try_create_tranche_vesting_schedule(
        funder,
        beneficiary,
        &token,
        &tranches,
    ));
    assert_eq!(tc.balance(funder), TOTAL);
    assert_eq!(tc.balance(&contract_id), 0);
}

#[test]
fn claim_tranche_rejects_non_beneficiary_and_wrong_index_signatures() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let funder = &accounts.deployer;
    let beneficiary = &accounts.user1;
    let id = create_cliffed_for_authz(&env, &client, funder, beneficiary, &token);

    env.ledger().set_timestamp(START + 1_000);
    let args: soroban_sdk::Vec<soroban_sdk::Val> = (id, 0_u32).into_val(&env);

    for signer in [&accounts.user2, &accounts.user3, funder] {
        env.mock_auths(&[MockAuth {
            address: signer,
            invoke: &MockAuthInvoke {
                contract: &contract_id,
                fn_name: "claim_tranche",
                args: args.clone(),
                sub_invokes: &[],
            },
        }]);
        assert_auth_abort!(client.try_claim_tranche(&id, &0));
        assert_eq!(tc.balance(beneficiary), 0);
        assert_eq!(tc.balance(&contract_id), TOTAL);
        assert_eq!(client.claimable_tranche(&id, &0), 2_000);
        assert_eq!(client.get_tranche_vesting_schedule(&id).claimed, 0);
    }

    // Beneficiary signature over the wrong tranche index is rejected.
    env.mock_auths(&[MockAuth {
        address: beneficiary,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "claim_tranche",
            args: (id, 0_u32).into_val(&env),
            sub_invokes: &[],
        },
    }]);
    assert_auth_abort!(client.try_claim_tranche(&id, &1));
    assert_eq!(tc.balance(beneficiary), 0);

    // Blank envelope aborts and preserves state.
    env.set_auths(&[]);
    assert_auth_abort!(client.try_claim_tranche(&id, &0));
    assert_eq!(tc.balance(&contract_id), TOTAL);
    assert_eq!(client.get_tranche_vesting_schedule(&id).claimed, 0);

    // The current beneficiary's signature alone pays exactly the tranche.
    env.mock_auths(&[MockAuth {
        address: beneficiary,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "claim_tranche",
            args: (id, 0_u32).into_val(&env),
            sub_invokes: &[],
        },
    }]);
    let paid = client
        .try_claim_tranche(&id, &0)
        .expect("outer ok")
        .expect("claim_tranche ok");
    assert_eq!(paid, 2_000);
    assert_eq!(tc.balance(beneficiary), 2_000);
    assert_eq!(tc.balance(&contract_id), TOTAL - 2_000);
    let stored = client.get_tranche_vesting_schedule(&id);
    assert_eq!(stored.claimed, 2_000);
    assert_eq!(stored.tranche_claimed.get(0), Some(2_000));
    assert_eq!(stored.tranche_claimed.get(1), Some(0));
}

#[test]
fn claim_tranche_authorization_tree_and_readonly_views() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let funder = &accounts.deployer;
    let beneficiary = &accounts.user1;
    let id = create_cliffed_for_authz(&env, &client, funder, beneficiary, &token);

    env.ledger().set_timestamp(START + 1_000);
    client.claim_tranche(&id, &0);
    assert_eq!(
        env.auths(),
        [(
            beneficiary.clone(),
            AuthorizedInvocation {
                function: AuthorizedFunction::Contract((
                    contract_id.clone(),
                    Symbol::new(&env, "claim_tranche"),
                    (id, 0_u32).into_val(&env),
                )),
                sub_invocations: std::vec![],
            },
        )],
    );

    // Read-only views succeed under a blank envelope.
    env.set_auths(&[]);
    assert_eq!(client.claimable_tranche(&id, &1), 2_666);
    assert_eq!(client.claimable(&id), 2_666);
    let stored = client.get_tranche_vesting_schedule(&id);
    assert_eq!(stored.beneficiary, *beneficiary);
    assert_eq!(stored.tranches.len(), 2);
}

#[test]
fn direct_reassignment_withdraws_an_outstanding_offer() {
    let (env, token, _tc, _contract_id, client, accounts) = setup!();
    env.mock_all_auths();
    let id = client.create_schedule(
        &accounts.deployer,
        &accounts.user1,
        &token,
        &TOTAL,
        &CLIFF,
        &DURATION,
    );
    let chosen = Address::generate(&env);

    // Offered to user2, then given directly to someone else.
    client.propose_reassignment(&id, &accounts.user2);
    client.reassign_beneficiary(&id, &chosen);

    assert_eq!(client.pending_beneficiary(&id), None);
    assert_eq!(
        client.try_accept_reassignment(&id),
        Err(Ok(soroban_forge_shared_utils::ForgeError::InvalidInput))
    );
    assert_eq!(client.get_schedule(&id).beneficiary, chosen);
}
