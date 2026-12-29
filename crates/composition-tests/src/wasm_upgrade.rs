//! Upgrades compiled contracts from one WASM to another.
//!
//! Natively registered contracts never change executable, so these tests build
//! the real WASMs and run them in the host.

extern crate std;

use soroban_forge_escrow::{EscrowStatus, SorobanForgeEscrowClient};
use soroban_forge_multi_sig_wallet::SorobanForgeMultiSigWalletClient;
use soroban_forge_shared_utils::ForgeError;
use soroban_forge_test_utils::TestAccounts;
use soroban_forge_upgrade_fixture::UpgradeFixtureClient;
use soroban_sdk::testutils::Address as _;
use soroban_sdk::token::{Client as TokenClient, StellarAssetClient};
use soroban_sdk::{vec, Address, BytesN, Env, InvokeError};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::vec::Vec;

const AMOUNT: i128 = 1_000;

struct Wasms {
    escrow: Vec<u8>,
    wallet: Vec<u8>,
    next: Vec<u8>,
}

fn cargo(root: &Path, target_dir: &Path, args: &[&str]) {
    let status = Command::new(env!("CARGO"))
        .current_dir(root)
        .args(args)
        .args(["--locked", "--release", "--target", "wasm32v1-none"])
        .env("CARGO_TARGET_DIR", target_dir)
        // The SDK refuses WASM builds without a matching CLI, which shakes the
        // contract spec afterwards. These artifacts are never published and
        // the host ignores the spec, so the unshaken build is enough.
        .env("STELLAR_CLI_VERSION", "30.1.0")
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .status()
        .expect("cargo should start");
    assert!(
        status.success(),
        "WASM build failed; is the wasm32v1-none target installed?"
    );
}

fn wasms() -> &'static Wasms {
    static WASMS: OnceLock<Wasms> = OnceLock::new();
    WASMS.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        // A separate directory, so this never waits on the outer build's lock.
        let target_dir: PathBuf = std::env::var_os("CARGO_TARGET_DIR")
            .map_or_else(|| root.join("target"), |dir| root.join(dir))
            .join("wasm-upgrade-tests");
        cargo(
            &root,
            &target_dir,
            &[
                "build",
                "-p",
                "soroban-forge-escrow",
                "-p",
                "soroban-forge-multi-sig-wallet",
            ],
        );
        cargo(
            &root,
            &target_dir,
            &[
                "rustc",
                "-p",
                "soroban-forge-upgrade-fixture",
                "--lib",
                "--crate-type",
                "cdylib",
            ],
        );
        let read = |name: &str| {
            std::fs::read(target_dir.join("wasm32v1-none/release").join(name))
                .expect("built WASM should exist")
        };
        Wasms {
            escrow: read("soroban_forge_escrow.wasm"),
            wallet: read("soroban_forge_multi_sig_wallet.wasm"),
            next: read("soroban_forge_upgrade_fixture.wasm"),
        }
    })
}

/// The unshaken spec makes the escrow WASM larger than the network allows. The
/// WASM size check covers the real artifacts.
fn disable_limits(env: &Env) {
    env.cost_estimate().disable_resource_limits();
    env.cost_estimate().budget().reset_unlimited();
}

struct Upgrade {
    env: Env,
    admin: Address,
    contract: Address,
    token: Address,
    accounts: TestAccounts,
    escrow_hash: BytesN<32>,
    next_hash: BytesN<32>,
}

impl Upgrade {
    /// Deploy the compiled escrow holding `funded` deposited escrows.
    fn new(funded: u64) -> Self {
        let env = Env::default();
        // The test host deploys through a wrapper, so the constructor's admin
        // signature is not at the root of the call.
        env.mock_all_auths_allowing_non_root_auth();
        disable_limits(&env);
        let admin = Address::generate(&env);
        let accounts = TestAccounts::generate(&env);
        let token = env
            .register_stellar_asset_contract_v2(Address::generate(&env))
            .address();
        let contract = env.register(wasms().escrow.as_slice(), (&admin,));
        env.mock_all_auths();
        let escrow_hash = env
            .deployer()
            .upload_contract_wasm(wasms().escrow.as_slice());
        let next_hash = env.deployer().upload_contract_wasm(wasms().next.as_slice());
        let client = SorobanForgeEscrowClient::new(&env, &contract);
        for id in 1..=funded {
            let amount = AMOUNT * i128::from(id);
            StellarAssetClient::new(&env, &token).mint(&accounts.user1, &amount);
            let created = client.create_escrow(
                &accounts.user1,
                &accounts.user2,
                &accounts.arbiter,
                &token,
                &amount,
                &86_400,
            );
            assert_eq!(created, id);
            client.deposit(&id);
        }
        Self {
            env,
            admin,
            contract,
            token,
            accounts,
            escrow_hash,
            next_hash,
        }
    }

    fn escrow(&self) -> SorobanForgeEscrowClient<'_> {
        SorobanForgeEscrowClient::new(&self.env, &self.contract)
    }

    fn next(&self) -> UpgradeFixtureClient<'_> {
        UpgradeFixtureClient::new(&self.env, &self.contract)
    }

    fn balance(&self, who: &Address) -> i128 {
        TokenClient::new(&self.env, &self.token).balance(who)
    }
}

#[test]
fn upgrade_runs_migrations_that_only_the_new_wasm_has() {
    let t = Upgrade::new(2);
    assert_eq!(t.escrow().storage_version(), 1);

    t.escrow().upgrade(&t.admin, &t.next_hash, &3);

    // Between the calls: new code, old schema, nothing migrated.
    assert_eq!(t.next().storage_version(), 1);
    assert_eq!(t.next().pending_upgrade(), Some(3));
    assert_eq!(t.next().migrated_amount(&1), None);

    t.next().migrate(&t.admin);

    assert_eq!(t.next().storage_version(), 3);
    assert_eq!(t.next().pending_upgrade(), None);
    assert_eq!(t.next().migrated_amount(&1), Some(AMOUNT));
    assert_eq!(t.next().migrated_amount(&2), Some(2 * AMOUNT));
    assert_eq!(t.balance(&t.contract), 3 * AMOUNT);
    assert_eq!(
        t.next().try_migrate(&t.admin),
        Err(Ok(ForgeError::InvalidState))
    );
}

#[test]
fn failed_migration_rolls_back_and_the_old_wasm_can_be_restored() {
    // Escrow 2 does not exist, so step 2 fails after step 1 has written.
    let t = Upgrade::new(1);
    t.escrow().upgrade(&t.admin, &t.next_hash, &3);

    assert_eq!(
        t.next().try_migrate(&t.admin),
        Err(Ok(ForgeError::NotFound))
    );
    assert_eq!(t.next().storage_version(), 1);
    assert_eq!(t.next().pending_upgrade(), Some(3));
    assert_eq!(t.next().migrated_amount(&1), None);

    t.next().cancel_upgrade(&t.admin);
    assert_eq!(t.next().pending_upgrade(), None);
    assert_eq!(
        t.next().try_cancel_upgrade(&t.admin),
        Err(Ok(ForgeError::InvalidState))
    );

    t.next().upgrade(&t.admin, &t.escrow_hash, &1);
    t.escrow().migrate(&t.admin);
    assert_eq!(t.escrow().pending_upgrade(), None);

    // The original escrow still works, with its stored record intact.
    assert_eq!(t.escrow().get_escrow(&1).amount, AMOUNT);
    assert_eq!(t.escrow().get_escrow(&1).status, EscrowStatus::Funded);
    t.escrow().release(&1);
    assert_eq!(t.balance(&t.accounts.user2), AMOUNT);
}

#[test]
fn only_the_recorded_admin_can_upgrade_migrate_or_cancel() {
    let t = Upgrade::new(1);
    let other = Address::generate(&t.env);
    let refused = Err(Ok(ForgeError::Unauthorized));
    assert_eq!(t.escrow().try_upgrade(&other, &t.next_hash, &2), refused);
    assert_eq!(t.escrow().pending_upgrade(), None);

    t.escrow().upgrade(&t.admin, &t.next_hash, &2);
    assert_eq!(t.next().try_migrate(&other), refused);
    assert_eq!(t.next().try_cancel_upgrade(&other), refused);

    // Naming the admin is not enough without their signature.
    t.env.set_auths(&[]);
    assert!(matches!(
        t.next().try_migrate(&t.admin),
        Err(Err(InvokeError::Abort))
    ));
    assert_eq!(t.next().storage_version(), 1);
    assert_eq!(t.next().pending_upgrade(), Some(2));
}

#[test]
fn wallet_upgrade_needs_the_owner_threshold() {
    let env = Env::default();
    env.mock_all_auths();
    disable_limits(&env);
    let a = TestAccounts::generate(&env);
    let owners = vec![&env, a.user1.clone(), a.user2.clone(), a.user3.clone()];
    let contract = env.register(wasms().wallet.as_slice(), (&owners, &2_u32));
    let hash = env
        .deployer()
        .upload_contract_wasm(wasms().wallet.as_slice());
    let wallet = SorobanForgeMultiSigWalletClient::new(&env, &contract);

    let one = vec![&env, a.user1.clone()];
    let repeated = vec![&env, a.user1.clone(), a.user1.clone()];
    let outsider = vec![&env, a.user1.clone(), a.arbiter.clone()];
    let two = vec![&env, a.user1.clone(), a.user2.clone()];
    let too_few = Err(Ok(ForgeError::InvalidInput));
    let not_owner = Err(Ok(ForgeError::Unauthorized));

    assert_eq!(wallet.try_upgrade(&one, &hash, &2), too_few);
    assert_eq!(wallet.try_upgrade(&repeated, &hash, &2), too_few);
    assert_eq!(wallet.try_upgrade(&outsider, &hash, &2), not_owner);
    assert_eq!(wallet.pending_upgrade(), None);

    wallet.upgrade(&two, &hash, &2);
    assert_eq!(wallet.try_migrate(&one), too_few);
    assert_eq!(wallet.try_cancel_upgrade(&one), too_few);
    wallet.migrate(&two);
    assert_eq!(wallet.storage_version(), 2);
    assert_eq!(wallet.pending_upgrade(), None);
    assert_eq!(wallet.get_threshold(), 2);

    wallet.upgrade(&two, &hash, &2);
    wallet.cancel_upgrade(&two);
    assert_eq!(wallet.pending_upgrade(), None);
}

#[test]
#[should_panic(expected = "constructor invocation has failed")]
fn wallet_with_an_unreachable_threshold_cannot_be_deployed() {
    let env = Env::default();
    let owners = vec![&env, Address::generate(&env)];
    env.register(wasms().wallet.as_slice(), (&owners, &2_u32));
}
