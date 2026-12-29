#![no_std]
//! Test-only "next version" of the escrow contract.
//!
//! The escrow is upgraded to this WASM by
//! `crates/composition-tests/src/wasm_upgrade.rs`. Its migrations read records
//! the escrow wrote and do not exist in the escrow's own code, so they can only
//! succeed when `migrate` runs from the new WASM. Never deploy it.

use soroban_forge_shared_utils::ForgeError;
use soroban_sdk::{
    contract, contractimpl, contracttype, Address, BytesN, Env, Map, Symbol, TryFromVal, Val,
};

/// Mirrors the escrow's storage key for a single-token record.
#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Escrow(u64),
}

/// Record that only this version writes.
#[contracttype]
#[derive(Clone)]
pub enum NextKey {
    MigratedAmount(u64),
}

#[contract]
pub struct UpgradeFixture;

/// Steps `1 -> 2` and `2 -> 3` each copy one escrow's amount (ids 1 and 2) to
/// a new record, and fail when that escrow does not exist.
fn migrate_step(env: &Env, from_version: u32) -> Result<(), ForgeError> {
    if from_version > 2 {
        return Err(ForgeError::InvalidInput);
    }
    let id = u64::from(from_version);
    let storage = env.storage().persistent();
    let record: Map<Symbol, Val> = storage
        .get(&DataKey::Escrow(id))
        .ok_or(ForgeError::NotFound)?;
    let amount = record
        .get(Symbol::new(env, "amount"))
        .and_then(|value| i128::try_from_val(env, &value).ok())
        .ok_or(ForgeError::InvalidState)?;
    storage.set(&NextKey::MigratedAmount(id), &amount);
    Ok(())
}

#[contractimpl]
impl UpgradeFixture {
    pub fn upgrade(
        env: Env,
        admin: Address,
        wasm_hash: BytesN<32>,
        target_version: u32,
    ) -> Result<(), ForgeError> {
        soroban_forge_shared_utils::upgrade_contract(&env, &admin, &wasm_hash, target_version)
    }

    pub fn migrate(env: Env, admin: Address) -> Result<(), ForgeError> {
        soroban_forge_shared_utils::migrate_contract(&env, &admin, migrate_step)
    }

    pub fn cancel_upgrade(env: Env, admin: Address) -> Result<(), ForgeError> {
        soroban_forge_shared_utils::cancel_pending_upgrade(&env, &admin)
    }

    pub fn storage_version(env: Env) -> u32 {
        soroban_forge_shared_utils::storage_version(&env)
    }

    pub fn pending_upgrade(env: Env) -> Option<u32> {
        soroban_forge_shared_utils::pending_target_version(&env)
    }

    pub fn migrated_amount(env: Env, escrow_id: u64) -> Option<i128> {
        env.storage()
            .persistent()
            .get(&NextKey::MigratedAmount(escrow_id))
    }
}
