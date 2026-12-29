//! Shared, transactional contract upgrade support.

use soroban_sdk::{Address, BytesN, ContractExecutable, Env, Symbol};

use crate::ForgeError;

/// Storage schema version assigned when an upgrade administrator is initialized.
pub const INITIAL_STORAGE_VERSION: u32 = 1;

/// Maximum number of migration steps applied in one invocation.
pub const MAX_MIGRATION_STEPS: u32 = 32;

const STORAGE_NAMESPACE: &str = "forge_upgrade_v1";
const ADMIN_FIELD: &str = "admin";
const VERSION_FIELD: &str = "schema_version";
const PENDING_TARGET_FIELD: &str = "pending_target";

fn storage_key(env: &Env, field: &str) -> (Symbol, Symbol) {
    (Symbol::new(env, STORAGE_NAMESPACE), Symbol::new(env, field))
}

/// Set the initial upgrade administrator and initialize the schema version.
///
/// The administrator must authorize this call. Deployments must invoke it
/// before exposing the contract to users.
pub fn initialize_upgrade_admin(env: &Env, admin: &Address) -> Result<(), ForgeError> {
    let storage = env.storage().instance();
    let admin_key = storage_key(env, ADMIN_FIELD);
    let version_key = storage_key(env, VERSION_FIELD);

    if storage.has(&admin_key) || storage.has(&version_key) {
        return Err(ForgeError::AlreadyInitialized);
    }

    admin.require_auth();
    storage.set(&admin_key, admin);
    storage.set(&version_key, &INITIAL_STORAGE_VERSION);
    Ok(())
}

/// Initialize framework storage without an upgrade administrator.
/// Used by contracts whose upgrade authority is derived from another
/// governance mechanism, such as the multi-sig owner threshold.
pub fn initialize_storage(env: &Env) -> Result<(), ForgeError> {
    let storage = env.storage().instance();
    let version_key = storage_key(env, VERSION_FIELD);
    if storage.has(&version_key) {
        return Err(ForgeError::AlreadyInitialized);
    }
    storage.set(&version_key, &INITIAL_STORAGE_VERSION);
    Ok(())
}

/// Return the current schema version, or zero before upgrade initialization.
pub fn storage_version(env: &Env) -> u32 {
    env.storage()
        .instance()
        .get(&storage_key(env, VERSION_FIELD))
        .unwrap_or(0)
}

/// Require the supplied address to be the initialized upgrade administrator.
pub fn require_upgrade_admin(env: &Env, admin: &Address) -> Result<(), ForgeError> {
    let stored_admin: Address = env
        .storage()
        .instance()
        .get(&storage_key(env, ADMIN_FIELD))
        .ok_or(ForgeError::NotInitialized)?;

    if stored_admin != *admin {
        return Err(ForgeError::Unauthorized);
    }

    admin.require_auth();
    Ok(())
}

/// Schedule an upgrade for the new WASM and replace the executable. Migrations
/// deliberately run later in the new code, not in this old invocation.
pub fn begin_upgrade(
    env: &Env,
    admin: &Address,
    wasm_hash: &BytesN<32>,
    target_version: u32,
) -> Result<(), ForgeError> {
    require_upgrade_admin(env, admin)?;
    schedule_upgrade(env, wasm_hash, target_version)
}

/// Schedule an upgrade whose authorization is enforced by the contract
/// itself (used by the multi-sig wallet's owner threshold).
pub fn schedule_upgrade(
    env: &Env,
    wasm_hash: &BytesN<32>,
    target_version: u32,
) -> Result<(), ForgeError> {
    let current = storage_version(env);
    if current == 0 {
        return Err(ForgeError::NotInitialized);
    }
    if target_version < current || target_version - current > MAX_MIGRATION_STEPS {
        return Err(ForgeError::InvalidInput);
    }

    env.storage()
        .instance()
        .set(&storage_key(env, PENDING_TARGET_FIELD), &target_version);
    env.deployer()
        .update_current_contract(ContractExecutable::Wasm(wasm_hash.clone()));
    Ok(())
}

/// Read a pending target version left by `begin_upgrade`.
pub fn pending_target_version(env: &Env) -> Option<u32> {
    env.storage()
        .instance()
        .get(&storage_key(env, PENDING_TARGET_FIELD))
}

/// Run migrations using code in the upgraded contract, after authorization.
pub fn migrate_contract<F>(env: &Env, admin: &Address, migrate_step: F) -> Result<(), ForgeError>
where
    F: FnMut(&Env, u32) -> Result<(), ForgeError>,
{
    require_upgrade_admin(env, admin)?;
    migrate_scheduled(env, migrate_step)
}

/// Run a scheduled upgrade using governance enforced by the calling contract.
pub fn migrate_scheduled<F>(env: &Env, mut migrate_step: F) -> Result<(), ForgeError>
where
    F: FnMut(&Env, u32) -> Result<(), ForgeError>,
{
    let target = pending_target_version(env).ok_or(ForgeError::InvalidState)?;
    run_migrations(env, target, &mut migrate_step)?;
    env.storage()
        .instance()
        .remove(&storage_key(env, PENDING_TARGET_FIELD));
    Ok(())
}

/// Abandon a pending migration, authorized by the upgrade administrator.
/// Fails with `InvalidState` when none is pending.
pub fn cancel_pending_upgrade(env: &Env, admin: &Address) -> Result<(), ForgeError> {
    require_upgrade_admin(env, admin)?;
    cancel_scheduled_upgrade(env)
}

/// Abandon a pending migration whose authorization is enforced by the
/// calling contract. The executable stays as it is.
pub fn cancel_scheduled_upgrade(env: &Env) -> Result<(), ForgeError> {
    let pending_key = storage_key(env, PENDING_TARGET_FIELD);
    if !env.storage().instance().has(&pending_key) {
        return Err(ForgeError::InvalidState);
    }
    env.storage().instance().remove(&pending_key);
    Ok(())
}

/// Run schema migrations in ascending order, updating the version after each
/// successful step. Soroban rolls all prior writes back if a step fails.
pub fn run_migrations<F>(
    env: &Env,
    target_version: u32,
    mut migrate_step: F,
) -> Result<(), ForgeError>
where
    F: FnMut(&Env, u32) -> Result<(), ForgeError>,
{
    let mut version = storage_version(env);
    if version == 0 {
        return Err(ForgeError::NotInitialized);
    }
    if target_version < version || target_version - version > MAX_MIGRATION_STEPS {
        return Err(ForgeError::InvalidInput);
    }

    let version_key = storage_key(env, VERSION_FIELD);
    while version < target_version {
        migrate_step(env, version)?;
        version += 1;
        env.storage().instance().set(&version_key, &version);
    }
    Ok(())
}

/// Replace the executing contract's WASM, leaving migrations to the new code.
pub fn upgrade_contract(
    env: &Env,
    admin: &Address,
    wasm_hash: &BytesN<32>,
    target_version: u32,
) -> Result<(), ForgeError> {
    begin_upgrade(env, admin, wasm_hash, target_version)
}

#[cfg(test)]
mod tests {
    use super::*;
    use soroban_sdk::{contract, contractimpl, testutils::Address as _, Address, Env};

    #[contract]
    struct MigrationHarness;

    #[contractimpl]
    impl MigrationHarness {
        pub fn initialize(env: Env, admin: Address) -> Result<(), ForgeError> {
            initialize_upgrade_admin(&env, &admin)
        }

        pub fn migrate(
            env: Env,
            target_version: u32,
            fail_at: Option<u32>,
        ) -> Result<(), ForgeError> {
            let steps_key = (
                Symbol::new(&env, "migration_test"),
                Symbol::new(&env, "steps"),
            );
            run_migrations(&env, target_version, |env, from_version| {
                let mut steps: u32 = env.storage().instance().get(&steps_key).unwrap_or(0);
                if from_version != INITIAL_STORAGE_VERSION + steps {
                    return Err(ForgeError::InvalidState);
                }
                steps += 1;
                env.storage().instance().set(&steps_key, &steps);
                if fail_at == Some(from_version) {
                    return Err(ForgeError::InvalidState);
                }
                Ok(())
            })
        }

        pub fn schedule_pending(env: Env, target_version: u32) {
            env.storage()
                .instance()
                .set(&storage_key(&env, PENDING_TARGET_FIELD), &target_version);
        }

        pub fn migrate_scheduled(env: Env, fail_at: Option<u32>) -> Result<(), ForgeError> {
            let steps_key = (
                Symbol::new(&env, "migration_test"),
                Symbol::new(&env, "scheduled_steps"),
            );
            migrate_scheduled(&env, |env, from_version| {
                let mut steps: u32 = env.storage().instance().get(&steps_key).unwrap_or(0);
                steps += 1;
                env.storage().instance().set(&steps_key, &steps);
                if fail_at == Some(from_version) {
                    return Err(ForgeError::InvalidState);
                }
                Ok(())
            })
        }

        pub fn scheduled_steps(env: Env) -> u32 {
            let key = (
                Symbol::new(&env, "migration_test"),
                Symbol::new(&env, "scheduled_steps"),
            );
            env.storage().instance().get(&key).unwrap_or(0)
        }

        pub fn authorize(env: Env, admin: Address) -> Result<(), ForgeError> {
            require_upgrade_admin(&env, &admin)
        }

        pub fn steps(env: Env) -> u32 {
            let key = (
                Symbol::new(&env, "migration_test"),
                Symbol::new(&env, "steps"),
            );
            env.storage().instance().get(&key).unwrap_or(0)
        }
    }

    #[test]
    fn migrations_run_in_order_and_advance_the_version() {
        let env = Env::default();
        env.mock_all_auths();
        let admin = Address::generate(&env);
        let contract_id = env.register(MigrationHarness, ());
        let client = MigrationHarnessClient::new(&env, &contract_id);
        client.initialize(&admin);

        client.migrate(&4, &None);

        assert_eq!(env.as_contract(&contract_id, || storage_version(&env)), 4);
        assert_eq!(client.steps(), 3);
    }

    #[test]
    fn migration_failure_rolls_back_prior_steps_and_version_writes() {
        let env = Env::default();
        env.mock_all_auths();
        let admin = Address::generate(&env);
        let contract_id = env.register(MigrationHarness, ());
        let client = MigrationHarnessClient::new(&env, &contract_id);
        client.initialize(&admin);

        let result = client.try_migrate(&4, &Some(2));
        assert!(result.is_err());
        assert_eq!(client.steps(), 0);

        let version_key = storage_key(&env, VERSION_FIELD);
        let version: u32 = env.as_contract(&contract_id, || {
            env.storage().instance().get(&version_key).unwrap()
        });
        assert_eq!(version, INITIAL_STORAGE_VERSION);
    }

    #[test]
    fn upgrade_admin_is_required_and_only_initialized_once() {
        let env = Env::default();
        env.mock_all_auths();
        let admin = Address::generate(&env);
        let contract_id = env.register(MigrationHarness, ());
        let client = MigrationHarnessClient::new(&env, &contract_id);
        client.initialize(&admin);

        let other = Address::generate(&env);
        let mismatch = env.as_contract(&contract_id, || require_upgrade_admin(&env, &other));
        assert_eq!(mismatch, Err(ForgeError::Unauthorized));

        let duplicate = client.try_initialize(&admin);
        assert!(duplicate.is_err());

        env.set_auths(&[]);
        let unauthorized = client.try_authorize(&admin);
        assert!(unauthorized.is_err());
    }

    #[test]
    fn migration_jump_is_bounded() {
        let env = Env::default();
        env.mock_all_auths();
        let admin = Address::generate(&env);
        let contract_id = env.register(MigrationHarness, ());
        let client = MigrationHarnessClient::new(&env, &contract_id);
        client.initialize(&admin);

        let target = INITIAL_STORAGE_VERSION + MAX_MIGRATION_STEPS + 1;
        let result = client.try_migrate(&target, &None);
        assert!(result.is_err());
    }

    #[test]
    fn scheduled_migration_runs_from_new_code_and_records_data() {
        let env = Env::default();
        env.mock_all_auths();
        let admin = Address::generate(&env);
        let contract_id = env.register(MigrationHarness, ());
        let client = MigrationHarnessClient::new(&env, &contract_id);
        client.initialize(&admin);
        client.schedule_pending(&3);

        client.migrate_scheduled(&None);

        assert_eq!(client.scheduled_steps(), 2);
        assert_eq!(env.as_contract(&contract_id, || storage_version(&env)), 3);
        assert_eq!(
            env.as_contract(&contract_id, || pending_target_version(&env)),
            None
        );
    }

    #[test]
    fn scheduled_migration_failure_keeps_pending_and_rolls_back() {
        let env = Env::default();
        env.mock_all_auths();
        let admin = Address::generate(&env);
        let contract_id = env.register(MigrationHarness, ());
        let client = MigrationHarnessClient::new(&env, &contract_id);
        client.initialize(&admin);
        client.schedule_pending(&3);

        let result = client.try_migrate_scheduled(&Some(2));

        assert!(result.is_err());
        assert_eq!(client.scheduled_steps(), 0);
        assert_eq!(
            env.as_contract(&contract_id, || pending_target_version(&env)),
            Some(3)
        );
        assert_eq!(env.as_contract(&contract_id, || storage_version(&env)), 1);
    }
}
