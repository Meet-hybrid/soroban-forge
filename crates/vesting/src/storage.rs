//! Persistent storage access and TTL maintenance for schedule records.
//!
//! Schedule-scoped records live in persistent storage under their existing
//! [`DataKey`] variants. Reads fall back to the matching instance key so a
//! contract upgraded from the instance-only layout can still serve old
//! records; every write moves the record to persistent storage, bumps its
//! TTL, and removes the legacy instance copy. `Count` and `LegacyIndexEnd`
//! stay in instance storage because they are single small scalars.

use soroban_forge_shared_utils::bump_entry;
use soroban_forge_shared_utils::ttl::{BUMP_AMOUNT, BUMP_THRESHOLD};
use soroban_forge_shared_utils::ForgeError;
use soroban_sdk::{Address, Env};

use crate::{DataKey, TrancheSchedule, TrancheVestingSchedule, Vesting, VestingSchedule};

impl Vesting {
    pub(super) fn load_linear(env: &Env, schedule_id: u64) -> Result<VestingSchedule, ForgeError> {
        let key = DataKey::Schedule(schedule_id);
        if let Some(schedule) = env.storage().persistent().get(&key) {
            return Ok(schedule);
        }
        env.storage()
            .instance()
            .get(&key)
            .ok_or(ForgeError::NotFound)
    }

    pub(super) fn store_linear(env: &Env, schedule_id: u64, schedule: &VestingSchedule) {
        let key = DataKey::Schedule(schedule_id);
        env.storage().persistent().set(&key, schedule);
        bump_entry(env, &key);
        remove_instance_if_present(env, &key);
    }

    pub(super) fn load_tranche(env: &Env, schedule_id: u64) -> Result<TrancheSchedule, ForgeError> {
        let key = DataKey::TrancheSchedule(schedule_id);
        if let Some(schedule) = env.storage().persistent().get(&key) {
            return Ok(schedule);
        }
        env.storage()
            .instance()
            .get(&key)
            .ok_or(ForgeError::NotFound)
    }

    pub(super) fn store_tranche(env: &Env, schedule_id: u64, schedule: &TrancheSchedule) {
        let key = DataKey::TrancheSchedule(schedule_id);
        env.storage().persistent().set(&key, schedule);
        bump_entry(env, &key);
        remove_instance_if_present(env, &key);
    }

    pub(super) fn load_tranche_vesting(
        env: &Env,
        schedule_id: u64,
    ) -> Result<TrancheVestingSchedule, ForgeError> {
        let key = DataKey::TrancheVesting(schedule_id);
        if let Some(schedule) = env.storage().persistent().get(&key) {
            return Ok(schedule);
        }
        env.storage()
            .instance()
            .get(&key)
            .ok_or(ForgeError::NotFound)
    }

    pub(super) fn store_tranche_vesting(
        env: &Env,
        schedule_id: u64,
        schedule: &TrancheVestingSchedule,
    ) {
        let key = DataKey::TrancheVesting(schedule_id);
        env.storage().persistent().set(&key, schedule);
        bump_entry(env, &key);
        remove_instance_if_present(env, &key);
    }

    pub(super) fn load_former_claim(env: &Env, schedule_id: u64, beneficiary: &Address) -> i128 {
        let key = DataKey::FormerBeneficiaryClaim(schedule_id, beneficiary.clone());
        env.storage()
            .persistent()
            .get(&key)
            .or_else(|| env.storage().instance().get(&key))
            .unwrap_or(0)
    }

    pub(super) fn store_former_claim(
        env: &Env,
        schedule_id: u64,
        beneficiary: &Address,
        balance: i128,
    ) {
        let key = DataKey::FormerBeneficiaryClaim(schedule_id, beneficiary.clone());
        if balance > 0 {
            env.storage().persistent().set(&key, &balance);
            bump_entry(env, &key);
        } else {
            env.storage().persistent().remove(&key);
        }
        remove_instance_if_present(env, &key);
    }

    pub(super) fn load_refunded(env: &Env, schedule_id: u64) -> i128 {
        let key = DataKey::RevokedRefund(schedule_id);
        env.storage()
            .persistent()
            .get(&key)
            .or_else(|| env.storage().instance().get(&key))
            .unwrap_or(0)
    }

    pub(super) fn store_refunded(env: &Env, schedule_id: u64, refunded: i128) {
        let key = DataKey::RevokedRefund(schedule_id);
        env.storage().persistent().set(&key, &refunded);
        bump_entry(env, &key);
        remove_instance_if_present(env, &key);
    }

    pub(super) fn load_pending(env: &Env, schedule_id: u64) -> Option<Address> {
        let key = DataKey::PendingBeneficiary(schedule_id);
        env.storage()
            .persistent()
            .get(&key)
            .or_else(|| env.storage().instance().get(&key))
    }

    pub(super) fn store_pending(env: &Env, schedule_id: u64, beneficiary: &Address) {
        let key = DataKey::PendingBeneficiary(schedule_id);
        env.storage().persistent().set(&key, beneficiary);
        bump_entry(env, &key);
        remove_instance_if_present(env, &key);
    }

    pub(super) fn remove_pending(env: &Env, schedule_id: u64) {
        let key = DataKey::PendingBeneficiary(schedule_id);
        env.storage().persistent().remove(&key);
        remove_instance_if_present(env, &key);
    }

    /// Extend the TTL of a schedule's per-id persistent entries without
    /// changing its business state. A legacy instance record is moved to
    /// persistent storage first so a keeper call completes its migration.
    pub(super) fn touch_schedule_ttl(env: &Env, schedule_id: u64) -> Result<(), ForgeError> {
        let linear_key = DataKey::Schedule(schedule_id);
        let tranche_key = DataKey::TrancheSchedule(schedule_id);
        let cliffed_key = DataKey::TrancheVesting(schedule_id);

        if env.storage().persistent().has(&linear_key) {
            bump_entry(env, &linear_key);
            let beneficiary = Self::load_linear(env, schedule_id)?.beneficiary;
            bump_companions(env, schedule_id, &beneficiary);
        } else if env.storage().instance().has(&linear_key) {
            let schedule = Self::load_linear(env, schedule_id)?;
            let beneficiary = schedule.beneficiary.clone();
            Self::store_linear(env, schedule_id, &schedule);
            migrate_companions(env, schedule_id, &beneficiary);
        } else if env.storage().persistent().has(&tranche_key) {
            bump_entry(env, &tranche_key);
        } else if env.storage().instance().has(&tranche_key) {
            let schedule = Self::load_tranche(env, schedule_id)?;
            Self::store_tranche(env, schedule_id, &schedule);
        } else if env.storage().persistent().has(&cliffed_key) {
            bump_entry(env, &cliffed_key);
        } else if env.storage().instance().has(&cliffed_key) {
            let schedule = Self::load_tranche_vesting(env, schedule_id)?;
            Self::store_tranche_vesting(env, schedule_id, &schedule);
        } else {
            return Err(ForgeError::NotFound);
        }
        Ok(())
    }
}

fn remove_instance_if_present(env: &Env, key: &DataKey) {
    if env.storage().instance().has(key) {
        env.storage().instance().remove(key);
    }
}

fn bump_if_persistent(env: &Env, key: &DataKey) {
    if env.storage().persistent().has(key) {
        env.storage()
            .persistent()
            .extend_ttl(key, BUMP_THRESHOLD, BUMP_AMOUNT);
    }
}

fn migrate_i128(env: &Env, key: &DataKey) {
    if env.storage().persistent().has(key) {
        bump_entry(env, key);
    } else if let Some(value) = env.storage().instance().get::<_, i128>(key) {
        env.storage().persistent().set(key, &value);
        bump_entry(env, key);
        remove_instance_if_present(env, key);
    }
}

fn migrate_address(env: &Env, key: &DataKey) {
    if env.storage().persistent().has(key) {
        bump_entry(env, key);
    } else if let Some(value) = env.storage().instance().get::<_, Address>(key) {
        env.storage().persistent().set(key, &value);
        bump_entry(env, key);
        remove_instance_if_present(env, key);
    }
}

fn bump_companions(env: &Env, schedule_id: u64, beneficiary: &Address) {
    bump_if_persistent(env, &DataKey::RevokedRefund(schedule_id));
    bump_if_persistent(env, &DataKey::PendingBeneficiary(schedule_id));
    bump_if_persistent(
        env,
        &DataKey::FormerBeneficiaryClaim(schedule_id, beneficiary.clone()),
    );
}

fn migrate_companions(env: &Env, schedule_id: u64, beneficiary: &Address) {
    migrate_i128(env, &DataKey::RevokedRefund(schedule_id));
    migrate_address(env, &DataKey::PendingBeneficiary(schedule_id));
    migrate_i128(
        env,
        &DataKey::FormerBeneficiaryClaim(schedule_id, beneficiary.clone()),
    );
}
