//! An owner can always be removed: the cost must not grow with the wallet's
//! history, and the owner being removed must not be able to veto it.

#![cfg(test)]

use super::*;
use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::{vec as svec, Env};

const DELAY: u64 = MIN_RECOVERY_DELAY_SECONDS;

struct Wallet {
    env: Env,
    client: SorobanForgeMultiSigWalletClient<'static>,
    a: Address,
    b: Address,
    rogue: Address,
}

fn wallet() -> Wallet {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register(
        MultiSigWallet,
        (&soroban_sdk::Vec::<Address>::new(&env), &0_u32),
    );
    let client = SorobanForgeMultiSigWalletClient::new(&env, &id);
    let (a, b, rogue) = (
        Address::generate(&env),
        Address::generate(&env),
        Address::generate(&env),
    );
    client.initialize(&svec![&env, a.clone(), b.clone(), rogue.clone()], &2);
    Wallet {
        env,
        client,
        a,
        b,
        rogue,
    }
}

impl Wallet {
    fn opaque(&self) -> u64 {
        let target = Address::generate(&self.env);
        self.client
            .submit(&self.rogue, &target, &Bytes::new(&self.env), &None)
    }

    fn remove_rogue(&self) {
        let id = self.client.remove_owner(&self.a, &self.rogue);
        self.client.confirm(&id, &self.a);
        self.client.confirm(&id, &self.b);
        self.client.execute(&id);
    }

    fn footprint(&self) -> u32 {
        let used = self.env.cost_estimate().resources();
        used.disk_read_entries + used.memory_read_entries + used.write_entries
    }
}

#[test]
fn removal_cost_does_not_grow_with_transaction_history() {
    let quiet = wallet();
    quiet.remove_rogue();
    let baseline = quiet.footprint();

    let busy = wallet();
    for _ in 0..60 {
        let id = busy.opaque();
        busy.client.confirm(&id, &busy.rogue);
    }
    busy.remove_rogue();
    assert!(
        busy.footprint() <= baseline + 2,
        "removal touched {} entries, {baseline} on a quiet wallet",
        busy.footprint()
    );
}

#[test]
fn recovery_cost_does_not_grow_with_transaction_history() {
    let run = |history: u32| {
        let w = wallet();
        let guardian = Address::generate(&w.env);
        w.client.set_guardians(
            &svec![&w.env, w.a.clone(), w.b.clone()],
            &svec![&w.env, guardian.clone()],
            &1,
            &DELAY,
        );
        for _ in 0..history {
            let id = w.opaque();
            w.client.confirm(&id, &w.rogue);
        }
        w.client
            .propose_recovery(&guardian, &w.rogue, &Address::generate(&w.env));
        w.env.ledger().set_timestamp(DELAY);
        w.client.execute_recovery(&w.rogue);
        w.footprint()
    };
    let (baseline, busy) = (run(0), run(60));
    assert!(
        busy <= baseline + 2,
        "{busy} entries, {baseline} on a quiet wallet"
    );
}

#[test]
fn an_owner_cannot_reject_their_own_removal() {
    let w = wallet();
    let id = w.client.remove_owner(&w.a, &w.rogue);
    assert_eq!(
        w.client.try_reject(&id, &w.rogue),
        Err(Ok(ForgeError::Unauthorized))
    );
    w.client.confirm(&id, &w.a);
    w.client.confirm(&id, &w.b);
    w.client.execute(&id);
    assert!(!w.client.is_owner(&w.rogue));
}

#[test]
fn other_owners_can_still_reject_a_removal() {
    let w = wallet();
    let id = w.client.remove_owner(&w.a, &w.rogue);
    w.client.reject(&id, &w.b);
    assert_eq!(w.client.get_tx(&id).status, TxStatus::Rejected);
}

#[test]
fn an_owner_added_back_must_confirm_older_transactions_again() {
    let w = wallet();
    let target = Address::generate(&w.env);
    let old = w.client.submit(&w.a, &target, &Bytes::new(&w.env), &None);
    w.client.confirm(&old, &w.rogue);
    w.client.confirm(&old, &w.a);
    w.remove_rogue();

    // The approval that carried the tx to the threshold no longer counts.
    assert_eq!(w.client.get_confirmations(&old), svec![&w.env, w.a.clone()]);
    assert_eq!(
        w.client.try_execute(&old),
        Err(Ok(ForgeError::InvalidInput))
    );

    let add = w.client.add_owner(&w.a, &w.rogue);
    w.client.confirm(&add, &w.a);
    w.client.confirm(&add, &w.b);
    w.client.execute(&add);
    assert_eq!(w.client.get_confirmations(&old), svec![&w.env, w.a.clone()]);

    // Confirming again works once, and a second removal voids it again.
    w.client.confirm(&old, &w.rogue);
    assert_eq!(w.client.get_confirmations(&old).len(), 2);
    assert_eq!(
        w.client.try_confirm(&old, &w.rogue),
        Err(Ok(ForgeError::InvalidInput))
    );
    w.remove_rogue();
    assert_eq!(w.client.get_confirmations(&old), svec![&w.env, w.a.clone()]);
}

#[test]
fn finished_transactions_keep_their_full_confirmation_history() {
    let w = wallet();
    let id = w.client.set_threshold(&w.a, &1);
    w.client.confirm(&id, &w.a);
    w.client.confirm(&id, &w.rogue);
    w.client.execute(&id);
    w.remove_rogue();
    assert!(w.client.get_confirmations(&id).contains(&w.rogue));
}
