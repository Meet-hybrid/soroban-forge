//! External arbiter registry: registration, removal, selection, and
//! selected-arbiter dispute resolution (issue #1003).

use crate::{Escrow, EscrowStatus, SorobanForgeEscrowClient};
use soroban_forge_shared_utils::ForgeError;
use soroban_sdk::testutils::{Address as _, Ledger as _, MockAuth, MockAuthInvoke};
use soroban_sdk::token::{Client as TokenClient, StellarAssetClient};
use soroban_sdk::{Address, Env, IntoVal, InvokeError};

const AMOUNT: i128 = 1_000;
const TIMEOUT: u64 = 1_000;

struct Fixture {
    env: Env,
    contract: Address,
    buyer: Address,
    seller: Address,
    arbiter: Address,
    other: Address,
    token: Address,
}

impl Fixture {
    fn new() -> Self {
        let env = Env::default();
        env.mock_all_auths();
        env.ledger().set_timestamp(1_000_000);
        let contract = env.register(Escrow, (&Address::generate(&env),));
        let buyer = Address::generate(&env);
        let token = env
            .register_stellar_asset_contract_v2(Address::generate(&env))
            .address();
        StellarAssetClient::new(&env, &token).mint(&buyer, &AMOUNT);
        Self {
            contract,
            buyer,
            seller: Address::generate(&env),
            arbiter: Address::generate(&env),
            other: Address::generate(&env),
            token,
            env,
        }
    }

    fn client(&self) -> SorobanForgeEscrowClient<'_> {
        SorobanForgeEscrowClient::new(&self.env, &self.contract)
    }

    fn bal(&self, who: &Address) -> i128 {
        TokenClient::new(&self.env, &self.token).balance(who)
    }

    fn create(&self, arbiter: &Address) -> u64 {
        self.client().create_escrow_with_registry(
            &self.buyer,
            &self.seller,
            arbiter,
            &self.token,
            &AMOUNT,
            &TIMEOUT,
        )
    }

    /// Registered arbiter, funded and disputed escrow.
    fn disputed(&self) -> u64 {
        self.client().register_arbiter(&self.arbiter);
        let id = self.create(&self.arbiter);
        self.client().deposit(&id);
        self.client().dispute(&id, &self.buyer);
        id
    }
}

#[test]
fn register_and_remove_round_trip() {
    let t = Fixture::new();
    let c = t.client();
    assert!(!c.is_arbiter_registered(&t.arbiter));
    c.register_arbiter(&t.arbiter);
    assert!(c.is_arbiter_registered(&t.arbiter));
    assert!(!c.is_arbiter_registered(&t.other));
    c.remove_arbiter(&t.arbiter);
    assert!(!c.is_arbiter_registered(&t.arbiter));
    // Can re-register after removal.
    c.register_arbiter(&t.arbiter);
    assert!(c.is_arbiter_registered(&t.arbiter));
}

#[test]
fn duplicate_registration_and_missing_removal_are_rejected() {
    let t = Fixture::new();
    let c = t.client();
    assert_eq!(
        c.try_remove_arbiter(&t.arbiter),
        Err(Ok(ForgeError::ArbiterNotRegistered))
    );
    c.register_arbiter(&t.arbiter);
    assert_eq!(
        c.try_register_arbiter(&t.arbiter),
        Err(Ok(ForgeError::ArbiterAlreadyRegistered))
    );
}

#[test]
fn registration_and_removal_require_the_arbiters_own_auth() {
    let t = Fixture::new();
    for (name, wrong_signer) in [("register_arbiter", &t.other), ("remove_arbiter", &t.other)] {
        if name == "remove_arbiter" {
            t.env.mock_all_auths();
            t.client().register_arbiter(&t.arbiter);
        }
        let invoke = MockAuthInvoke {
            contract: &t.contract,
            fn_name: name,
            args: (t.arbiter.clone(),).into_val(&t.env),
            sub_invokes: &[],
        };
        t.env.mock_auths(&[MockAuth {
            address: wrong_signer,
            invoke: &invoke,
        }]);
        let res = if name == "register_arbiter" {
            t.client().try_register_arbiter(&t.arbiter)
        } else {
            t.client().try_remove_arbiter(&t.arbiter)
        };
        assert_eq!(res, Err(Err(InvokeError::Abort)), "{name}");
    }
    t.env.mock_all_auths();
    // The wrong-signer remove attempt left the registration intact.
    assert!(t.client().is_arbiter_registered(&t.arbiter));
}

#[test]
fn selecting_an_unregistered_arbiter_is_rejected() {
    let t = Fixture::new();
    let res = t.client().try_create_escrow_with_registry(
        &t.buyer, &t.seller, &t.arbiter, &t.token, &AMOUNT, &TIMEOUT,
    );
    assert_eq!(res, Err(Ok(ForgeError::ArbiterNotRegistered)));

    // A removed arbiter can no longer be selected either.
    t.client().register_arbiter(&t.arbiter);
    t.client().remove_arbiter(&t.arbiter);
    let res = t.client().try_create_escrow_with_registry(
        &t.buyer, &t.seller, &t.arbiter, &t.token, &AMOUNT, &TIMEOUT,
    );
    assert_eq!(res, Err(Ok(ForgeError::ArbiterNotRegistered)));
}

#[test]
fn selection_is_recorded_on_the_escrow() {
    let t = Fixture::new();
    t.client().register_arbiter(&t.arbiter);
    let id = t.create(&t.arbiter);
    let e = t.client().get_escrow(&id);
    assert_eq!(e.arbiter, t.arbiter);
    assert_eq!(e.status, EscrowStatus::Pending);
}

#[test]
fn only_the_selected_arbiter_can_resolve() {
    let t = Fixture::new();
    let id = t.disputed();
    // Another registered arbiter is not the selected one.
    t.client().register_arbiter(&t.other);
    let invoke = MockAuthInvoke {
        contract: &t.contract,
        fn_name: "resolve",
        args: (id, true).into_val(&t.env),
        sub_invokes: &[],
    };
    for wrong in [&t.other, &t.buyer, &t.seller] {
        t.env.mock_auths(&[MockAuth {
            address: wrong,
            invoke: &invoke,
        }]);
        assert_eq!(
            t.client().try_resolve(&id, &true),
            Err(Err(InvokeError::Abort))
        );
    }
    assert_eq!(t.client().get_status(&id), EscrowStatus::Disputed);
    assert_eq!(t.bal(&t.contract), AMOUNT);

    t.env.mock_auths(&[MockAuth {
        address: &t.arbiter,
        invoke: &invoke,
    }]);
    t.client().resolve(&id, &true);
    assert_eq!(t.client().get_status(&id), EscrowStatus::Completed);
}

#[test]
fn resolution_is_final_and_conserves_funds() {
    for in_favor_of_seller in [true, false] {
        let t = Fixture::new();
        let id = t.disputed();
        t.client().resolve(&id, &in_favor_of_seller);

        let (seller, buyer) = if in_favor_of_seller {
            (AMOUNT, 0)
        } else {
            (0, AMOUNT)
        };
        assert_eq!(t.bal(&t.seller), seller);
        assert_eq!(t.bal(&t.buyer), buyer);
        assert_eq!(t.bal(&t.contract), 0);
        assert_eq!(t.bal(&t.seller) + t.bal(&t.buyer), AMOUNT);

        // Final: neither direction can be re-resolved, nor other exits used.
        for dir in [true, false] {
            assert_eq!(
                t.client().try_resolve(&id, &dir),
                Err(Ok(ForgeError::InvalidInput))
            );
        }
        assert!(t.client().try_refund(&id).is_err());
        assert!(t.client().try_refund_expired(&id).is_err());
        assert_eq!(t.bal(&t.seller) + t.bal(&t.buyer), AMOUNT);
    }
}

#[test]
fn resolve_pays_only_the_remaining_balance_after_partial_release() {
    let t = Fixture::new();
    t.client().register_arbiter(&t.arbiter);
    let id = t.create(&t.arbiter);
    t.client().deposit(&id);
    t.client().release_partial(&id, &400);
    t.client().dispute(&id, &t.seller);
    t.client().resolve(&id, &false);
    assert_eq!(t.bal(&t.seller), 400);
    assert_eq!(t.bal(&t.buyer), 600);
    assert_eq!(t.bal(&t.contract), 0);
}

#[test]
fn removal_does_not_strand_an_existing_escrow() {
    let t = Fixture::new();
    let id = t.disputed();
    t.client().remove_arbiter(&t.arbiter);
    assert!(!t.client().is_arbiter_registered(&t.arbiter));
    // The selected arbiter can still resolve after leaving the registry.
    t.client().resolve(&id, &true);
    assert_eq!(t.bal(&t.seller), AMOUNT);
}

#[test]
fn resolve_requires_a_dispute() {
    let t = Fixture::new();
    t.client().register_arbiter(&t.arbiter);
    let id = t.create(&t.arbiter);
    t.client().deposit(&id);
    assert_eq!(
        t.client().try_resolve(&id, &true),
        Err(Ok(ForgeError::InvalidInput))
    );
}

#[test]
fn refund_and_expiry_paths_still_work_with_a_registered_arbiter() {
    // Seller refund.
    let t = Fixture::new();
    t.client().register_arbiter(&t.arbiter);
    let id = t.create(&t.arbiter);
    t.client().deposit(&id);
    t.client().refund(&id);
    assert_eq!(t.client().get_status(&id), EscrowStatus::Refunded);
    assert_eq!(t.bal(&t.buyer), AMOUNT);
    assert_eq!(t.bal(&t.contract), 0);

    // Permissionless expiry refund.
    let t = Fixture::new();
    t.client().register_arbiter(&t.arbiter);
    let id = t.create(&t.arbiter);
    t.client().deposit(&id);
    t.env
        .ledger()
        .set_timestamp(t.env.ledger().timestamp() + TIMEOUT + 1);
    t.client().refund_expired(&id);
    assert_eq!(t.bal(&t.buyer), AMOUNT);
    assert_eq!(t.bal(&t.contract), 0);
}

#[test]
fn disputed_escrow_cannot_be_expiry_refunded() {
    let t = Fixture::new();
    let id = t.disputed();
    t.env
        .ledger()
        .set_timestamp(t.env.ledger().timestamp() + TIMEOUT + 1);
    assert!(t.client().try_refund_expired(&id).is_err());
    assert_eq!(t.bal(&t.contract), AMOUNT);
}
