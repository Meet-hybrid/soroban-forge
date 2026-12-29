use super::{SorobanForgeVestingClient, Vesting};
use soroban_sdk::token::StellarAssetClient;
use soroban_sdk::{testutils::Address as _, Address, Env};

#[test]
fn resource_report_scenario() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register(Vesting, (&Address::generate(&env),));
    let client = SorobanForgeVestingClient::new(&env, &contract_id);
    let funder = Address::generate(&env);
    let beneficiary = Address::generate(&env);
    let token = env
        .register_stellar_asset_contract_v2(Address::generate(&env))
        .address();
    // The funder pays the schedule's total in at creation.
    StellarAssetClient::new(&env, &token).mint(&funder, &10_000);

    assert_eq!(
        client.create_schedule(&funder, &beneficiary, &token, &10_000, &1_000, &4_000),
        1
    );
    soroban_forge_test_utils::emit_resource_report(&env, "vesting.create_schedule");
}
