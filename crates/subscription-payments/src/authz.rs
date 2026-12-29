//! Negative authorization tests for subscription payments.
//!
//! Authorization model:
//! - `subscribe` requires the subscriber.
//! - `charge` requires the provider; pull-mode charges spend the
//!   subscriber's token allowance, so the subscriber does not sign them.
//! - `cancel` requires the subscriber.
//! - `authorize_provider` / `revoke_provider` require the subscriber.
//! - `subscribe_on_behalf_of` requires the provider + a subscriber opt-in.
//! - `pause` and `resume` require the subscriber.
//! - `charge_catchup` requires the provider and spends the same allowance.

use crate::{
    MetricQuota, SorobanForgeSubscriptionPaymentsClient, SubscriptionPayments, SubscriptionStatus,
};
use soroban_sdk::testutils::{
    Address as _, AuthorizedFunction, AuthorizedInvocation, Ledger as _, MockAuth, MockAuthInvoke,
};
use soroban_sdk::token::{StellarAssetClient, TokenClient};
use soroban_sdk::{Address, Env, IntoVal, InvokeError, Symbol};

const START: u64 = 1_000_000;
const PERIOD: u64 = 1_000;
const AMOUNT: i128 = 250;

macro_rules! setup {
    () => {{
        let env = Env::default();
        env.mock_all_auths_allowing_non_root_auth();
        env.ledger().set_timestamp(START);

        let admin = Address::generate(&env);
        let sac = env.register_stellar_asset_contract_v2(admin);
        let token = sac.address();
        let token_admin = StellarAssetClient::new(&env, &token);

        let contract_id = env.register(SubscriptionPayments, (&Address::generate(&env),));
        let client = SorobanForgeSubscriptionPaymentsClient::new(&env, &contract_id);
        let accounts = soroban_forge_test_utils::TestAccounts::generate(&env);
        token_admin.mint(&accounts.user1, &10_000_i128);

        (env, token, contract_id, client, accounts)
    }};
}

macro_rules! assert_auth_abort {
    ($res:expr) => {
        assert!(
            matches!($res, Err(Err(InvokeError::Abort))),
            "expected auth abort, got {:?}",
            $res
        );
    };
}

#[test]
fn subscribe_accepts_subscriber_signature() {
    let (env, token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;

    env.mock_auths(&[MockAuth {
        address: subscriber,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "subscribe",
            args: (subscriber, provider, &token, AMOUNT, PERIOD).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    let id = client
        .try_subscribe(subscriber, provider, &token, &AMOUNT, &PERIOD)
        .expect("outer ok")
        .expect("contract ok");

    let sub = client.get_subscription(&id);
    assert_eq!(sub.subscriber, *subscriber);
    assert_eq!(sub.provider, *provider);
}

#[test]
fn subscribe_rejects_signature_from_non_subscriber() {
    let (env, token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;

    // Armed with provider auth instead of subscriber
    env.mock_auths(&[MockAuth {
        address: provider,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "subscribe",
            args: (subscriber, provider, &token, AMOUNT, PERIOD).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    let res = client.try_subscribe(subscriber, provider, &token, &AMOUNT, &PERIOD);
    assert_auth_abort!(res);
}

#[test]
fn deposit_rejects_signature_from_non_subscriber() {
    let (env, _token, contract_id, client, accounts) = setup!();
    let id = client.subscribe(&accounts.user1, &accounts.user2, &_token, &AMOUNT, &PERIOD);
    let wrong_signer = &accounts.user2;
    env.mock_auths(&[MockAuth {
        address: wrong_signer,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "deposit",
            args: (&id, AMOUNT).into_val(&env),
            sub_invokes: &[],
        },
    }]);
    assert_auth_abort!(client.try_deposit(&id, &AMOUNT));
}

#[test]
fn withdraw_balance_rejects_signature_from_non_subscriber() {
    let (env, token, contract_id, client, accounts) = setup!();
    let id = client.subscribe(&accounts.user1, &accounts.user2, &token, &AMOUNT, &PERIOD);
    client.deposit(&id, &AMOUNT);
    let wrong_signer = &accounts.user2;
    env.mock_auths(&[MockAuth {
        address: wrong_signer,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "withdraw_balance",
            args: (&id, AMOUNT).into_val(&env),
            sub_invokes: &[],
        },
    }]);
    assert_auth_abort!(client.try_withdraw_balance(&id, &AMOUNT));
}

fn provider_only(
    env: &Env,
    contract_id: &Address,
    provider: &Address,
    fn_name: &str,
    args: soroban_sdk::Vec<soroban_sdk::Val>,
) {
    env.mock_auths(&[MockAuth {
        address: provider,
        invoke: &MockAuthInvoke {
            contract: contract_id,
            fn_name,
            args,
            sub_invokes: &[],
        },
    }]);
}

#[test]
fn charge_bills_on_the_provider_signature_alone_under_the_allowance() {
    let (env, token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;
    crate::approve_pulls(&env, &token, subscriber, &contract_id);
    let id = client.subscribe(subscriber, provider, &token, &AMOUNT, &PERIOD);
    env.ledger().set_timestamp(START + PERIOD);
    let tokens = TokenClient::new(&env, &token);
    let allowance = tokens.allowance(subscriber, &contract_id);

    provider_only(&env, &contract_id, provider, "charge", (id,).into_val(&env));

    let billed = client.try_charge(&id).expect("outer ok").unwrap();
    assert_eq!(billed, AMOUNT);
    assert_eq!(tokens.balance(subscriber), 10_000 - AMOUNT);
    assert_eq!(tokens.balance(provider), AMOUNT);
    assert_eq!(
        tokens.allowance(subscriber, &contract_id),
        allowance - AMOUNT
    );
    assert_eq!(
        client.get_subscription(&id).status,
        SubscriptionStatus::Active
    );
}

#[test]
fn charge_without_an_allowance_moves_nothing_and_goes_past_due() {
    let (env, token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;
    let id = client.subscribe(subscriber, provider, &token, &AMOUNT, &PERIOD);
    env.ledger().set_timestamp(START + PERIOD);

    provider_only(&env, &contract_id, provider, "charge", (id,).into_val(&env));

    assert_eq!(client.try_charge(&id).expect("outer ok").unwrap(), 0);
    let tokens = TokenClient::new(&env, &token);
    assert_eq!(tokens.balance(subscriber), 10_000);
    assert_eq!(tokens.balance(provider), 0);
    let sub = client.get_subscription(&id);
    assert_eq!(sub.status, SubscriptionStatus::PastDue);
    assert_eq!(sub.last_charged, START);
}

#[test]
fn charge_with_too_small_an_allowance_moves_nothing() {
    let (env, token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;
    TokenClient::new(&env, &token).approve(
        subscriber,
        &contract_id,
        &(AMOUNT - 1),
        &(env.ledger().sequence() + 1_000),
    );
    let id = client.subscribe(subscriber, provider, &token, &AMOUNT, &PERIOD);
    env.ledger().set_timestamp(START + PERIOD);

    provider_only(&env, &contract_id, provider, "charge", (id,).into_val(&env));

    assert_eq!(client.try_charge(&id).expect("outer ok").unwrap(), 0);
    assert_eq!(TokenClient::new(&env, &token).balance(provider), 0);
    assert_eq!(
        client.get_subscription(&id).status,
        SubscriptionStatus::PastDue
    );
}

#[test]
fn auto_topup_pulls_on_the_provider_signature_alone_under_the_allowance() {
    let (env, token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;
    crate::approve_pulls(&env, &token, subscriber, &contract_id);
    let id = client.subscribe(subscriber, provider, &token, &AMOUNT, &PERIOD);
    client.deposit(&id, &1);
    client.configure_auto_topup(&id, &0, &(AMOUNT * 2));
    env.ledger().set_timestamp(START + PERIOD);

    provider_only(&env, &contract_id, provider, "charge", (id,).into_val(&env));

    assert_eq!(client.try_charge(&id).expect("outer ok").unwrap(), AMOUNT);
    let tokens = TokenClient::new(&env, &token);
    assert_eq!(tokens.balance(provider), AMOUNT);
    assert_eq!(tokens.balance(subscriber), 10_000 - 1 - AMOUNT * 2);
    assert_eq!(
        client.get_subscription(&id).prepaid_balance,
        Some(1 + AMOUNT * 2 - AMOUNT)
    );
}

#[test]
fn charge_rejects_subscriber_signature() {
    let (env, token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;

    let id = client.subscribe(subscriber, provider, &token, &AMOUNT, &PERIOD);

    env.ledger().set_timestamp(START + PERIOD);

    // Subscriber trying to call charge instead of provider
    env.mock_auths(&[MockAuth {
        address: subscriber,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "charge",
            args: (id,).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    let res = client.try_charge(&id);
    assert_auth_abort!(res);
}

#[test]
fn cancel_accepts_subscriber_signature() {
    let (env, token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;

    let id = client.subscribe(subscriber, provider, &token, &AMOUNT, &PERIOD);

    env.mock_auths(&[MockAuth {
        address: subscriber,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "cancel",
            args: (id,).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    client.try_cancel(&id).expect("outer ok").unwrap();
    let sub = client.get_subscription(&id);
    assert_eq!(sub.status, SubscriptionStatus::Cancelled);
}

#[test]
fn cancel_rejects_provider_signature() {
    let (env, token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;

    let id = client.subscribe(subscriber, provider, &token, &AMOUNT, &PERIOD);

    // Provider trying to cancel
    env.mock_auths(&[MockAuth {
        address: provider,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "cancel",
            args: (id,).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    let res = client.try_cancel(&id);
    assert_auth_abort!(res);

    let sub = client.get_subscription(&id);
    assert_eq!(sub.status, SubscriptionStatus::Active);
}

#[test]
fn authorize_provider_accepts_subscriber_signature() {
    let (env, _token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;

    env.mock_auths(&[MockAuth {
        address: subscriber,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "authorize_provider",
            args: (subscriber, provider).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    client
        .try_authorize_provider(subscriber, provider)
        .expect("outer ok")
        .expect("contract ok");
    assert!(client.is_provider_authorized(subscriber, provider));
}

#[test]
fn authorize_provider_rejects_non_subscriber_signature() {
    let (env, _token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;

    // Armed with the provider's auth instead of the subscriber's.
    env.mock_auths(&[MockAuth {
        address: provider,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "authorize_provider",
            args: (subscriber, provider).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    let res = client.try_authorize_provider(subscriber, provider);
    assert_auth_abort!(res);
    assert!(!client.is_provider_authorized(subscriber, provider));
}

#[test]
fn revoke_provider_accepts_subscriber_signature() {
    let (env, _token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;

    client.authorize_provider(subscriber, provider);
    assert!(client.is_provider_authorized(subscriber, provider));

    env.mock_auths(&[MockAuth {
        address: subscriber,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "revoke_provider",
            args: (subscriber, provider).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    client
        .try_revoke_provider(subscriber, provider)
        .expect("outer ok")
        .expect("contract ok");
    assert!(!client.is_provider_authorized(subscriber, provider));
}

#[test]
fn revoke_provider_rejects_non_subscriber_signature() {
    let (env, _token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;

    client.authorize_provider(subscriber, provider);

    env.mock_auths(&[MockAuth {
        address: provider,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "revoke_provider",
            args: (subscriber, provider).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    let res = client.try_revoke_provider(subscriber, provider);
    assert_auth_abort!(res);
    // The opt-in survives the failed revoke.
    assert!(client.is_provider_authorized(subscriber, provider));
}

#[test]
fn subscribe_on_behalf_of_accepts_provider_signature() {
    let (env, token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;

    client.authorize_provider(subscriber, provider);

    env.mock_auths(&[MockAuth {
        address: provider,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "subscribe_on_behalf_of",
            args: (provider, subscriber, &token, AMOUNT, PERIOD).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    let id = client
        .try_subscribe_on_behalf_of(provider, subscriber, &token, &AMOUNT, &PERIOD)
        .expect("outer ok")
        .expect("contract ok");

    let sub = client.get_subscription(&id);
    assert_eq!(sub.subscriber, *subscriber);
    assert_eq!(sub.provider, *provider);
    assert_eq!(sub.status, SubscriptionStatus::Active);
}

#[test]
fn subscribe_on_behalf_of_rejects_provider_without_subscriber_opt_in() {
    let (env, token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;

    // No opt-in recorded: even a provider signature must fail.
    env.mock_auths(&[MockAuth {
        address: provider,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "subscribe_on_behalf_of",
            args: (provider, subscriber, &token, AMOUNT, PERIOD).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    let res = client.try_subscribe_on_behalf_of(provider, subscriber, &token, &AMOUNT, &PERIOD);
    assert!(matches!(res, Err(Ok(crate::ForgeError::Unauthorized))));
    assert_eq!(client.get_subscription_count(), 0);
}

#[test]
fn subscribe_on_behalf_of_rejects_subscriber_signature() {
    let (env, token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;

    client.authorize_provider(subscriber, provider);

    // The subscriber trying to call subscribe_on_behalf_of as if they were
    // the provider: the entrypoint demands the provider's signature.
    env.mock_auths(&[MockAuth {
        address: subscriber,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "subscribe_on_behalf_of",
            args: (provider, subscriber, &token, AMOUNT, PERIOD).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    let res = client.try_subscribe_on_behalf_of(provider, subscriber, &token, &AMOUNT, &PERIOD);
    assert_auth_abort!(res);
    assert_eq!(client.get_subscription_count(), 0);
}

#[test]
fn subscribe_on_behalf_of_rejects_unauthorized_third_party() {
    let (env, token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;
    let stranger = &accounts.arbiter;

    client.authorize_provider(subscriber, provider);

    env.mock_auths(&[MockAuth {
        address: stranger,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "subscribe_on_behalf_of",
            args: (provider, subscriber, &token, AMOUNT, PERIOD).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    let res = client.try_subscribe_on_behalf_of(provider, subscriber, &token, &AMOUNT, &PERIOD);
    assert_auth_abort!(res);
    assert_eq!(client.get_subscription_count(), 0);
}

#[test]
fn pause_accepts_subscriber_signature() {
    let (env, token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;
    let id = client.subscribe(subscriber, provider, &token, &AMOUNT, &PERIOD);

    env.mock_auths(&[MockAuth {
        address: subscriber,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "pause",
            args: (id,).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    client.try_pause(&id).expect("outer ok").unwrap();
    let sub = client.get_subscription(&id);
    assert_eq!(sub.status, SubscriptionStatus::Paused);
    assert_eq!(sub.paused_at, Some(START));
}

#[test]
fn pause_rejects_provider_signature() {
    let (env, token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;
    let id = client.subscribe(subscriber, provider, &token, &AMOUNT, &PERIOD);
    let before = client.get_subscription(&id);

    env.mock_auths(&[MockAuth {
        address: provider,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "pause",
            args: (id,).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    assert_auth_abort!(client.try_pause(&id));
    assert_eq!(client.get_subscription(&id), before);
}

#[test]
fn pause_rejects_third_party_signature() {
    let (env, token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;
    let third_party = &accounts.user3;
    let id = client.subscribe(subscriber, provider, &token, &AMOUNT, &PERIOD);

    env.mock_auths(&[MockAuth {
        address: third_party,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "pause",
            args: (id,).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    assert_auth_abort!(client.try_pause(&id));
    assert_eq!(
        client.get_subscription(&id).status,
        SubscriptionStatus::Active
    );
}

#[test]
fn pause_rejects_signature_replayed_for_another_subscription() {
    let (env, token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;
    let first_id = client.subscribe(subscriber, provider, &token, &AMOUNT, &PERIOD);
    let second_id = client.subscribe(subscriber, provider, &token, &AMOUNT, &PERIOD);

    env.mock_auths(&[MockAuth {
        address: subscriber,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "pause",
            args: (first_id,).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    assert_auth_abort!(client.try_pause(&second_id));
    assert_eq!(
        client.get_subscription(&first_id).status,
        SubscriptionStatus::Active
    );
    assert_eq!(
        client.get_subscription(&second_id).status,
        SubscriptionStatus::Active
    );
}

#[test]
fn blank_envelope_aborts_pause_without_changing_state() {
    let (env, token, _contract_id, client, accounts) = setup!();
    let id = client.subscribe(&accounts.user1, &accounts.user2, &token, &AMOUNT, &PERIOD);
    let before = client.get_subscription(&id);
    env.mock_auths(&[]);

    assert_auth_abort!(client.try_pause(&id));
    assert_eq!(client.get_subscription(&id), before);
}

#[test]
fn resume_accepts_subscriber_signature() {
    let (env, token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;
    let id = client.subscribe(subscriber, provider, &token, &AMOUNT, &PERIOD);
    client.pause(&id);
    env.ledger().set_timestamp(START + 500);

    env.mock_auths(&[MockAuth {
        address: subscriber,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "resume",
            args: (id,).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    client.try_resume(&id).expect("outer ok").unwrap();
    let sub = client.get_subscription(&id);
    assert_eq!(sub.status, SubscriptionStatus::Active);
    assert_eq!(sub.paused_at, None);
    assert_eq!(sub.last_charged, START + 500);
}

#[test]
fn resume_rejects_non_subscriber_signature() {
    let (env, token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;
    let id = client.subscribe(subscriber, provider, &token, &AMOUNT, &PERIOD);
    client.pause(&id);
    let before = client.get_subscription(&id);

    env.mock_auths(&[MockAuth {
        address: provider,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "resume",
            args: (id,).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    assert_auth_abort!(client.try_resume(&id));
    assert_eq!(client.get_subscription(&id), before);
}

#[test]
fn resume_rejects_signature_replayed_for_another_subscription() {
    let (env, token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;
    let first_id = client.subscribe(subscriber, provider, &token, &AMOUNT, &PERIOD);
    let second_id = client.subscribe(subscriber, provider, &token, &AMOUNT, &PERIOD);
    client.pause(&first_id);
    client.pause(&second_id);

    env.mock_auths(&[MockAuth {
        address: subscriber,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "resume",
            args: (first_id,).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    assert_auth_abort!(client.try_resume(&second_id));
    assert_eq!(
        client.get_subscription(&first_id).status,
        SubscriptionStatus::Paused
    );
    assert_eq!(
        client.get_subscription(&second_id).status,
        SubscriptionStatus::Paused
    );
}

#[test]
fn blank_envelope_aborts_resume_without_changing_state() {
    let (env, token, _contract_id, client, accounts) = setup!();
    let id = client.subscribe(&accounts.user1, &accounts.user2, &token, &AMOUNT, &PERIOD);
    client.pause(&id);
    let before = client.get_subscription(&id);
    env.mock_auths(&[]);

    assert_auth_abort!(client.try_resume(&id));
    assert_eq!(client.get_subscription(&id), before);
}

#[test]
fn charge_catchup_bills_on_the_provider_signature_alone_under_the_allowance() {
    let (env, token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;
    crate::approve_pulls(&env, &token, subscriber, &contract_id);
    let id = client.subscribe(subscriber, provider, &token, &AMOUNT, &PERIOD);
    env.ledger().set_timestamp(START + PERIOD * 2);

    provider_only(
        &env,
        &contract_id,
        provider,
        "charge_catchup",
        (id, 2_u32).into_val(&env),
    );

    let billed = client
        .try_charge_catchup(&id, &2)
        .expect("outer ok")
        .unwrap();
    assert_eq!(billed, AMOUNT * 2);
    assert_eq!(TokenClient::new(&env, &token).balance(provider), AMOUNT * 2);
    assert_eq!(
        client.get_subscription(&id).last_charged,
        START + PERIOD * 2
    );
}

#[test]
fn charge_catchup_without_an_allowance_fails_and_changes_nothing() {
    let (env, token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;
    let id = client.subscribe(subscriber, provider, &token, &AMOUNT, &PERIOD);
    env.ledger().set_timestamp(START + PERIOD);
    let before = client.get_subscription(&id);

    provider_only(
        &env,
        &contract_id,
        provider,
        "charge_catchup",
        (id, 1_u32).into_val(&env),
    );

    assert!(client.try_charge_catchup(&id, &1).is_err());
    assert_eq!(client.get_subscription(&id), before);
    assert_eq!(TokenClient::new(&env, &token).balance(subscriber), 10_000);
}

#[test]
fn charge_catchup_rejects_subscriber_signature() {
    let (env, token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;
    let id = client.subscribe(subscriber, provider, &token, &AMOUNT, &PERIOD);
    env.ledger().set_timestamp(START + PERIOD);
    let before = client.get_subscription(&id);
    let subscriber_balance = StellarAssetClient::new(&env, &token).balance(subscriber);

    env.mock_auths(&[MockAuth {
        address: subscriber,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "charge_catchup",
            args: (id, 1_u32).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    assert_auth_abort!(client.try_charge_catchup(&id, &1));
    assert_eq!(client.get_subscription(&id), before);
    assert_eq!(
        StellarAssetClient::new(&env, &token).balance(subscriber),
        subscriber_balance
    );
}

#[test]
fn charge_catchup_rejects_third_party_signature() {
    let (env, token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;
    let third_party = &accounts.user3;
    let id = client.subscribe(subscriber, provider, &token, &AMOUNT, &PERIOD);
    env.ledger().set_timestamp(START + PERIOD);

    env.mock_auths(&[MockAuth {
        address: third_party,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "charge_catchup",
            args: (id, 1_u32).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    assert_auth_abort!(client.try_charge_catchup(&id, &1));
    assert_eq!(client.get_subscription(&id).last_charged, START);
}

#[test]
fn charge_catchup_rejects_signature_replayed_with_different_max_periods() {
    let (env, token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;
    let id = client.subscribe(subscriber, provider, &token, &AMOUNT, &PERIOD);
    env.ledger().set_timestamp(START + PERIOD * 2);

    env.mock_auths(&[MockAuth {
        address: provider,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "charge_catchup",
            args: (id, 1_u32).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    assert_auth_abort!(client.try_charge_catchup(&id, &2));
    assert_eq!(client.get_subscription(&id).last_charged, START);
}

#[test]
fn blank_envelope_aborts_charge_catchup_without_changing_state_or_balances() {
    let (env, token, _contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;
    let id = client.subscribe(subscriber, provider, &token, &AMOUNT, &PERIOD);
    env.ledger().set_timestamp(START + PERIOD);
    let before = client.get_subscription(&id);
    let token_client = StellarAssetClient::new(&env, &token);
    let subscriber_balance = token_client.balance(subscriber);
    let provider_balance = token_client.balance(provider);
    env.mock_auths(&[]);

    assert_auth_abort!(client.try_charge_catchup(&id, &1));
    assert_eq!(client.get_subscription(&id), before);
    assert_eq!(token_client.balance(subscriber), subscriber_balance);
    assert_eq!(token_client.balance(provider), provider_balance);
}

#[test]
fn set_quotas_rejects_provider_signature_and_preserves_subscription() {
    let (env, token, contract_id, client, accounts) = setup!();
    let id = client.subscribe(&accounts.user1, &accounts.user2, &token, &AMOUNT, &PERIOD);
    let quotas = soroban_sdk::vec![
        &env,
        MetricQuota {
            metric: Symbol::new(&env, "api_calls"),
            included_units: 10,
            overage_price: 2,
            bucket_units: 5,
            max_overage_units: None,
        },
    ];
    let before = client.get_subscription(&id);
    env.mock_auths(&[MockAuth {
        address: &accounts.user2,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "set_quotas",
            args: (id, quotas.clone()).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    assert_auth_abort!(client.try_set_quotas(&id, &quotas));
    assert_eq!(client.get_subscription(&id), before);
}

#[test]
fn record_usage_rejects_subscriber_signature_and_preserves_meter() {
    let (env, token, contract_id, client, accounts) = setup!();
    let id = client.subscribe(&accounts.user1, &accounts.user2, &token, &AMOUNT, &PERIOD);
    let quotas = soroban_sdk::vec![
        &env,
        MetricQuota {
            metric: Symbol::new(&env, "api_calls"),
            included_units: 10,
            overage_price: 2,
            bucket_units: 5,
            max_overage_units: None,
        },
    ];
    client.set_quotas(&id, &quotas);
    let metric = Symbol::new(&env, "api_calls");
    env.mock_auths(&[MockAuth {
        address: &accounts.user1,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "record_usage",
            args: (id, metric.clone(), 3_u64).into_val(&env),
            sub_invokes: &[],
        },
    }]);

    assert_auth_abort!(client.try_record_usage(&id, &metric, &3));
    assert_eq!(client.get_usage(&id, &metric).units, 0);
}

#[test]
fn charge_catchup_authorization_tree_contains_only_the_provider() {
    let (env, token, contract_id, client, accounts) = setup!();
    let subscriber = &accounts.user1;
    let provider = &accounts.user2;
    crate::approve_pulls(&env, &token, subscriber, &contract_id);
    let id = client.subscribe(subscriber, provider, &token, &AMOUNT, &PERIOD);
    env.ledger().set_timestamp(START + PERIOD);
    env.mock_all_auths_allowing_non_root_auth();

    assert_eq!(client.charge_catchup(&id, &1), AMOUNT);

    // The token pull runs under the subscriber's allowance with the contract
    // as spender, so no subscriber signature is part of the charge.
    assert_eq!(
        env.auths(),
        [(
            provider.clone(),
            AuthorizedInvocation {
                function: AuthorizedFunction::Contract((
                    contract_id.clone(),
                    Symbol::new(&env, "charge_catchup"),
                    (id, 1_u32).into_val(&env),
                )),
                sub_invocations: std::vec![],
            },
        )],
    );
}

// ---- #971: negative authorization for the remaining entrypoints ----

fn arm_wrong_signer(
    env: &Env,
    contract_id: &Address,
    wrong: &Address,
    fn_name: &str,
    args: soroban_sdk::Vec<soroban_sdk::Val>,
) {
    env.mock_auths(&[MockAuth {
        address: wrong,
        invoke: &MockAuthInvoke {
            contract: contract_id,
            fn_name,
            args,
            sub_invokes: &[],
        },
    }]);
}

#[test]
fn set_grace_period_rejects_non_subscriber() {
    let (env, token, contract_id, client, accounts) = setup!();
    let id = client.subscribe(&accounts.user1, &accounts.user2, &token, &AMOUNT, &PERIOD);
    arm_wrong_signer(
        &env,
        &contract_id,
        &accounts.user2,
        "set_grace_period",
        (id, 500_u64).into_val(&env),
    );
    assert_auth_abort!(client.try_set_grace_period(&id, &500));
}

#[test]
fn propose_and_cancel_provider_change_reject_non_subscriber() {
    let (env, token, contract_id, client, accounts) = setup!();
    let id = client.subscribe(&accounts.user1, &accounts.user2, &token, &AMOUNT, &PERIOD);
    arm_wrong_signer(
        &env,
        &contract_id,
        &accounts.user2,
        "propose_provider",
        (id, &accounts.user3).into_val(&env),
    );
    assert_auth_abort!(client.try_propose_provider(&id, &accounts.user3));
    env.mock_all_auths_allowing_non_root_auth();
    client.propose_provider(&id, &accounts.user3);
    arm_wrong_signer(
        &env,
        &contract_id,
        &accounts.user3,
        "cancel_provider_change",
        (id,).into_val(&env),
    );
    assert_auth_abort!(client.try_cancel_provider_change(&id));
    assert_eq!(client.pending_provider(&id), Some(accounts.user3.clone()));
}

#[test]
fn accept_provider_rejects_non_pending_provider() {
    let (env, token, contract_id, client, accounts) = setup!();
    let id = client.subscribe(&accounts.user1, &accounts.user2, &token, &AMOUNT, &PERIOD);
    client.propose_provider(&id, &accounts.user3);
    arm_wrong_signer(
        &env,
        &contract_id,
        &accounts.user2,
        "accept_provider",
        (id, &accounts.user3).into_val(&env),
    );
    assert_auth_abort!(client.try_accept_provider(&id, &accounts.user3));
}

#[test]
fn set_rollover_cap_rejects_non_subscriber() {
    let (env, token, contract_id, client, accounts) = setup!();
    let id = client.subscribe(&accounts.user1, &accounts.user2, &token, &AMOUNT, &PERIOD);
    let metric = Symbol::new(&env, "calls");
    arm_wrong_signer(
        &env,
        &contract_id,
        &accounts.user2,
        "set_rollover_cap",
        (id, &metric, 10_u64).into_val(&env),
    );
    assert_auth_abort!(client.try_set_rollover_cap(&id, &metric, &10));
}

#[test]
fn subscribe_with_trial_rejects_non_subscriber() {
    let (env, token, contract_id, client, accounts) = setup!();
    arm_wrong_signer(
        &env,
        &contract_id,
        &accounts.user2,
        "subscribe_with_trial",
        (
            &accounts.user1,
            &accounts.user2,
            &token,
            AMOUNT,
            PERIOD,
            100_u64,
        )
            .into_val(&env),
    );
    assert_auth_abort!(client.try_subscribe_with_trial(
        &accounts.user1,
        &accounts.user2,
        &token,
        &AMOUNT,
        &PERIOD,
        &100
    ));
}

#[test]
fn change_plan_rejects_missing_either_signature() {
    let (env, token, contract_id, client, accounts) = setup!();
    let id = client.subscribe(&accounts.user1, &accounts.user2, &token, &AMOUNT, &PERIOD);
    // Subscriber only: provider consent missing.
    arm_wrong_signer(
        &env,
        &contract_id,
        &accounts.user1,
        "change_plan",
        (id, AMOUNT + 1).into_val(&env),
    );
    assert_auth_abort!(client.try_change_plan(&id, &(AMOUNT + 1)));
    // Provider only: subscriber consent missing.
    arm_wrong_signer(
        &env,
        &contract_id,
        &accounts.user2,
        "change_plan",
        (id, AMOUNT + 1).into_val(&env),
    );
    assert_auth_abort!(client.try_change_plan(&id, &(AMOUNT + 1)));
    assert_eq!(client.get_subscription(&id).amount, AMOUNT);
}

#[test]
fn change_to_plan_rejects_missing_either_signature() {
    let (env, token, contract_id, client, accounts) = setup!();
    let original = client.create_plan(
        &accounts.user2,
        &token,
        &AMOUNT,
        &PERIOD,
        &soroban_sdk::Vec::new(&env),
    );
    let target = client.create_plan(
        &accounts.user2,
        &token,
        &(AMOUNT + 1),
        &PERIOD,
        &soroban_sdk::Vec::new(&env),
    );
    let id = client.subscribe_to_plan(&original, &accounts.user1);
    // Subscriber only, then provider only.
    for signer in [&accounts.user1, &accounts.user2] {
        arm_wrong_signer(
            &env,
            &contract_id,
            signer,
            "change_to_plan",
            (id, target).into_val(&env),
        );
        assert_auth_abort!(client.try_change_to_plan(&id, &target));
    }
    assert_eq!(client.get_subscription(&id).amount, AMOUNT);
}

#[test]
fn plan_enrollment_and_withdrawal_reject_wrong_signers() {
    let (env, token, contract_id, client, accounts) = setup!();
    let plan_id = client.create_plan(
        &accounts.user2,
        &token,
        &AMOUNT,
        &PERIOD,
        &soroban_sdk::Vec::new(&env),
    );

    arm_wrong_signer(
        &env,
        &contract_id,
        &accounts.user2,
        "subscribe_to_plan",
        (plan_id, &accounts.user1).into_val(&env),
    );
    assert_auth_abort!(client.try_subscribe_to_plan(&plan_id, &accounts.user1));

    arm_wrong_signer(
        &env,
        &contract_id,
        &accounts.user1,
        "cancel_plan",
        (plan_id,).into_val(&env),
    );
    assert_auth_abort!(client.try_cancel_plan(&plan_id));
    assert!(client.get_plan(&plan_id).active);
}

#[test]
fn auto_topup_configure_and_disable_reject_non_subscriber() {
    let (env, token, contract_id, client, accounts) = setup!();
    let id = client.subscribe(&accounts.user1, &accounts.user2, &token, &AMOUNT, &PERIOD);
    client.deposit(&id, &AMOUNT);
    arm_wrong_signer(
        &env,
        &contract_id,
        &accounts.user2,
        "configure_auto_topup",
        (id, 10_i128, AMOUNT).into_val(&env),
    );
    assert_auth_abort!(client.try_configure_auto_topup(&id, &10, &AMOUNT));
    env.mock_all_auths_allowing_non_root_auth();
    client.configure_auto_topup(&id, &10, &AMOUNT);
    arm_wrong_signer(
        &env,
        &contract_id,
        &accounts.user2,
        "disable_auto_topup",
        (id,).into_val(&env),
    );
    assert_auth_abort!(client.try_disable_auto_topup(&id));
    assert!(client.get_auto_topup(&id).is_some());
}

#[test]
fn cancel_by_provider_rejects_subscriber_signature() {
    let (env, token, contract_id, client, accounts) = setup!();
    let id = client.subscribe(&accounts.user1, &accounts.user2, &token, &AMOUNT, &PERIOD);
    arm_wrong_signer(
        &env,
        &contract_id,
        &accounts.user1,
        "cancel_by_provider",
        (id,).into_val(&env),
    );
    assert_auth_abort!(client.try_cancel_by_provider(&id));
    assert_eq!(
        client.get_subscription(&id).status,
        SubscriptionStatus::Active
    );
}

#[test]
fn recover_surplus_rejects_non_subscriber_and_auths_show_subscriber_only() {
    let (env, token, contract_id, client, accounts) = setup!();
    let id = client.subscribe(&accounts.user1, &accounts.user2, &token, &AMOUNT, &PERIOD);
    client.deposit(&id, &(AMOUNT * 2));
    arm_wrong_signer(
        &env,
        &contract_id,
        &accounts.user2,
        "recover_surplus",
        (id,).into_val(&env),
    );
    assert_auth_abort!(client.try_recover_surplus(&id));
    assert_eq!(
        client.get_subscription(&id).prepaid_balance,
        Some(AMOUNT * 2)
    );

    env.mock_all_auths_allowing_non_root_auth();
    assert_eq!(client.recover_surplus(&id), AMOUNT);
    assert_eq!(
        env.auths(),
        [(
            accounts.user1.clone(),
            AuthorizedInvocation {
                function: AuthorizedFunction::Contract((
                    contract_id.clone(),
                    Symbol::new(&env, "recover_surplus"),
                    (id,).into_val(&env),
                )),
                sub_invocations: std::vec![],
            },
        )],
    );
}
