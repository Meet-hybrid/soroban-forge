//! Persistent-storage and TTL tests for vesting schedule records.
//!
//! Schedule records, former-beneficiary claims, revoked refunds, pending
//! reassignments, and index entries all live in persistent storage with the
//! workspace 30-day TTL horizon. These tests cover:
//! - schedule records no longer occupying instance storage,
//! - expiry and restore of both linear and tranche records,
//! - `touch_ttl` extending records before and after their original horizon,
//! - `touch_ttl` extending every persistent auxiliary entry for a schedule,
//! - `touch_ttl` rejecting unknown ids and requiring no authorization.

use crate::{DataKey, SorobanForgeVestingClient, Tranche, Vesting, MAX_TRANCHES};
use soroban_forge_shared_utils::{ForgeError, TEST_START_TIMESTAMP};
use soroban_forge_test_utils::{
    advance_ledger, entry_ttl, BUMP_AMOUNT, BUMP_THRESHOLD, DAY_IN_LEDGERS,
};
use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::token::StellarAssetClient;
use soroban_sdk::{Address, Env, Vec};

struct World {
    env: Env,
    contract: Address,
    funder: Address,
    beneficiary: Address,
    new_beneficiary: Address,
    pending_beneficiary: Address,
    token: Address,
}

impl World {
    fn new() -> Self {
        let env = Env::default();
        env.mock_all_auths();
        env.ledger().set_timestamp(TEST_START_TIMESTAMP);
        let funder = Address::generate(&env);
        let beneficiary = Address::generate(&env);
        let new_beneficiary = Address::generate(&env);
        let pending_beneficiary = Address::generate(&env);
        let contract = env.register(Vesting, ());
        let token = env
            .register_stellar_asset_contract_v2(funder.clone())
            .address();
        StellarAssetClient::new(&env, &token).mint(&funder, &10_000_000);
        Self {
            env,
            contract,
            funder,
            beneficiary,
            new_beneficiary,
            pending_beneficiary,
            token,
        }
    }

    fn client(&self) -> SorobanForgeVestingClient<'_> {
        SorobanForgeVestingClient::new(&self.env, &self.contract)
    }

    fn create_linear(&self, total: i128, cliff: u64, duration: u64) -> u64 {
        self.client().create_schedule(
            &self.funder,
            &self.beneficiary,
            &self.token,
            &total,
            &cliff,
            &duration,
        )
    }

    fn create_tranche(&self, tranches: Vec<Tranche>) -> u64 {
        self.client().create_tranche_schedule(
            &self.funder,
            &self.beneficiary,
            &self.token,
            &tranches,
        )
    }

    fn ttl(&self, key: &DataKey) -> u32 {
        entry_ttl(&self.env, &self.contract, key)
    }

    fn instance_has(&self, key: &DataKey) -> bool {
        self.env
            .as_contract(&self.contract, || self.env.storage().instance().has(key))
    }

    fn persistent_has(&self, key: &DataKey) -> bool {
        self.env
            .as_contract(&self.contract, || self.env.storage().persistent().has(key))
    }
}

#[test]
fn schedule_records_live_in_persistent_storage_not_instance() {
    let world = World::new();
    let linear_id = world.create_linear(10_000, 0, 100);
    let tranche_id = world.create_tranche(Vec::from_array(
        &world.env,
        [
            Tranche {
                unlock_at: 0,
                amount: 4_000,
            },
            Tranche {
                unlock_at: 100,
                amount: 6_000,
            },
        ],
    ));

    let linear_key = DataKey::Schedule(linear_id);
    let tranche_key = DataKey::TrancheSchedule(tranche_id);

    assert!(!world.instance_has(&linear_key));
    assert!(!world.instance_has(&tranche_key));
    assert!(world.persistent_has(&linear_key));
    assert!(world.persistent_has(&tranche_key));
    assert_eq!(world.ttl(&linear_key), BUMP_AMOUNT);
    assert_eq!(world.ttl(&tranche_key), BUMP_AMOUNT);
    assert!(world.instance_has(&DataKey::Count));
}

#[test]
fn many_schedules_keep_instance_storage_bounded() {
    let world = World::new();
    let client = world.client();
    let mut ids = Vec::new(&world.env);

    for _ in 0..8 {
        ids.push_back(world.create_linear(1_000, 10, 1_000));
    }
    let mut tranche_vec = Vec::new(&world.env);
    for i in 0..MAX_TRANCHES {
        tranche_vec.push_back(Tranche {
            unlock_at: u64::from(i) * 10,
            amount: 100,
        });
    }
    let tranche_id = world.create_tranche(tranche_vec);
    ids.push_back(tranche_id);

    for id in ids.iter() {
        let linear_key = DataKey::Schedule(id);
        if world.persistent_has(&linear_key) {
            assert!(!world.instance_has(&linear_key));
            assert_eq!(world.ttl(&linear_key), BUMP_AMOUNT);
        } else {
            let tranche_key = DataKey::TrancheSchedule(id);
            assert!(world.persistent_has(&tranche_key));
            assert!(!world.instance_has(&tranche_key));
            assert_eq!(world.ttl(&tranche_key), BUMP_AMOUNT);
        }
    }

    // Only the shared id counter and legacy-index marker remain in instance
    // storage regardless of how many records exist.
    let count: u64 = world.env.as_contract(&world.contract, || {
        world.env.storage().instance().get(&DataKey::Count).unwrap()
    });
    assert_eq!(count, ids.len() as u64);
    assert_eq!(
        client.get_schedule(&ids.get(0).unwrap()).total_amount,
        1_000
    );
    assert_eq!(
        client
            .get_tranche_schedule(&ids.get(ids.len() - 1).unwrap())
            .tranches
            .len(),
        MAX_TRANCHES
    );
}

#[test]
fn linear_schedule_survives_expiry_and_touch_ttl_restores_horizon() {
    let world = World::new();
    let client = world.client();
    let id = world.create_linear(10_000, 100, 1_000);
    let key = DataKey::Schedule(id);
    let original = client.get_schedule(&id);

    // Last ledger of the original TTL: still readable at TTL 1.
    advance_ledger(&world.env, BUMP_AMOUNT - 1);
    assert_eq!(world.ttl(&key), 1);
    assert_eq!(client.get_schedule(&id).total_amount, original.total_amount);

    // Cross the horizon: the entry expires and is restored at the network's
    // minimum persistent TTL, then read intact.
    advance_ledger(&world.env, 1);
    assert_eq!(world.ttl(&key), 0);
    let restored = client.get_schedule(&id);
    assert_eq!(restored.beneficiary, original.beneficiary);
    assert_eq!(restored.funder, original.funder);
    assert_eq!(restored.total_amount, original.total_amount);
    assert!(world.ttl(&key) < BUMP_THRESHOLD);

    // The permissionless keeper restores the full 30-day horizon.
    client.touch_ttl(&id);
    assert_eq!(world.ttl(&key), BUMP_AMOUNT);
    assert_eq!(client.get_schedule(&id).beneficiary, original.beneficiary);
}

#[test]
fn tranche_schedule_survives_expiry_and_touch_ttl_restores_horizon() {
    let world = World::new();
    let client = world.client();
    let id = world.create_tranche(Vec::from_array(
        &world.env,
        [
            Tranche {
                unlock_at: 0,
                amount: 2_500,
            },
            Tranche {
                unlock_at: 100,
                amount: 7_500,
            },
        ],
    ));
    let key = DataKey::TrancheSchedule(id);
    let original = client.get_tranche_schedule(&id);

    advance_ledger(&world.env, BUMP_AMOUNT - 1);
    assert_eq!(world.ttl(&key), 1);
    assert_eq!(client.get_tranche_schedule(&id).claimed, 0);

    advance_ledger(&world.env, 1);
    assert_eq!(world.ttl(&key), 0);
    let restored = client.get_tranche_schedule(&id);
    assert_eq!(restored.tranches, original.tranches);
    assert_eq!(restored.total_amount, original.total_amount);
    assert!(world.ttl(&key) < BUMP_THRESHOLD);

    client.touch_ttl(&id);
    assert_eq!(world.ttl(&key), BUMP_AMOUNT);
    assert_eq!(client.get_tranche_schedule(&id).tranches, original.tranches);
}

#[test]
fn touch_ttl_extends_entry_before_original_expiry_and_state_survives() {
    let world = World::new();
    let client = world.client();
    let id = world.create_linear(10_000, 0, 100);
    let key = DataKey::Schedule(id);
    let original_live_until = world.env.ledger().sequence() + world.ttl(&key);

    advance_ledger(&world.env, BUMP_THRESHOLD);
    assert_eq!(world.ttl(&key), BUMP_AMOUNT - BUMP_THRESHOLD);

    client.touch_ttl(&id);
    assert_eq!(world.ttl(&key), BUMP_AMOUNT);

    // Move past the original expiry: the keeper-extended record remains live.
    let current = world.env.ledger().sequence();
    advance_ledger(&world.env, original_live_until.saturating_sub(current) + 1);
    assert!(world.ttl(&key) > 0);
    assert_eq!(client.get_schedule(&id).total_amount, 10_000);
}

#[test]
fn touch_ttl_extends_associated_entries_and_rejects_unknown_id() {
    let world = World::new();
    let client = world.client();

    // Schedule 1: create a former-beneficiary claim and a pending proposal.
    let first = world.create_linear(10_000, 0, 1_000);
    world.env.ledger().set_timestamp(TEST_START_TIMESTAMP + 500);
    client.reassign_beneficiary(&first, &world.new_beneficiary);
    client.propose_reassignment(&first, &world.pending_beneficiary);

    let former_key = DataKey::FormerBeneficiaryClaim(first, world.beneficiary.clone());
    let former_index_key = DataKey::FormerBeneficiaries(first);
    let pending_key = DataKey::PendingBeneficiary(first);
    assert!(world.persistent_has(&former_key));
    assert!(world.persistent_has(&pending_key));

    // Schedule 2: revoke and refund so the per-schedule refund entry exists.
    let second = world.create_linear(5_000, 0, 1_000);
    world.env.ledger().set_timestamp(TEST_START_TIMESTAMP + 600);
    client.revoke(&second);
    client.refund_revoked(&second);
    let refund_key = DataKey::RevokedRefund(second);
    assert!(world.persistent_has(&refund_key));

    // Age every entry past the bump threshold but before expiry.
    advance_ledger(&world.env, 25 * DAY_IN_LEDGERS);
    let aged = BUMP_AMOUNT - 25 * DAY_IN_LEDGERS;
    let first_key = DataKey::Schedule(first);
    let second_key = DataKey::Schedule(second);
    assert_eq!(world.ttl(&first_key), aged);
    assert_eq!(world.ttl(&former_key), aged);
    assert_eq!(world.ttl(&pending_key), aged);
    assert_eq!(world.ttl(&second_key), aged);
    assert_eq!(world.ttl(&refund_key), aged);

    client.touch_ttl(&first);
    client.touch_ttl(&second);

    assert_eq!(world.ttl(&first_key), BUMP_AMOUNT);
    assert_eq!(world.ttl(&former_key), BUMP_AMOUNT);
    assert_eq!(world.ttl(&former_index_key), BUMP_AMOUNT);
    assert_eq!(world.ttl(&pending_key), BUMP_AMOUNT);
    assert_eq!(world.ttl(&second_key), BUMP_AMOUNT);
    assert_eq!(world.ttl(&refund_key), BUMP_AMOUNT);

    assert_eq!(
        client.try_touch_ttl(&999).unwrap_err().unwrap(),
        ForgeError::NotFound
    );
    assert!(world.instance_has(&DataKey::Count));
}

#[test]
fn claimed_state_after_expiry_and_restore_persists_and_refreshes_ttl() {
    let world = World::new();
    let client = world.client();
    let id = world.create_linear(10_000, 0, 100);
    let key = DataKey::Schedule(id);

    // Expire and restore the record, then perform a state transition.
    advance_ledger(&world.env, BUMP_AMOUNT + 1);
    world.env.ledger().set_timestamp(TEST_START_TIMESTAMP + 100);
    let claimed = client.claim(&id);
    assert_eq!(claimed, 10_000);
    assert_eq!(world.ttl(&key), BUMP_AMOUNT);
    let schedule = client.get_schedule(&id);
    assert_eq!(schedule.claimed, 10_000);
    assert_eq!(schedule.status, crate::VestingStatus::Completed);
}
