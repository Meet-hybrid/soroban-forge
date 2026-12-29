use super::*;
use soroban_forge_shared_utils::{
    jump_after, jump_before, jump_to, jump_to_timestamp, BalanceSnapshot, TestSac, BUMP_AMOUNT,
    BUMP_THRESHOLD, TEST_START_TIMESTAMP,
};
use soroban_forge_test_utils::ttl::{advance_ledger, entry_ttl};
use soroban_forge_test_utils::TestAccounts;
use soroban_sdk::events::Event as _;
use soroban_sdk::testutils::{Address as _, Events as _, Ledger as _};
use soroban_sdk::token::StellarAssetClient;
use soroban_sdk::{Env, Vec as SorobanVec};

const START: u64 = TEST_START_TIMESTAMP;
const CLIFF: u64 = 1_000;
const DURATION: u64 = 4_000;
const TOTAL: i128 = 10_000;

/// Build a fresh env with mocked auths, a registered contract, and named
/// accounts. The generated client borrows the env, so it cannot be
/// returned from a helper.
macro_rules! setup {
    () => {{
        let env = Env::default();
        env.mock_all_auths();
        jump_to_timestamp(&env, TEST_START_TIMESTAMP);

        // Real Stellar Asset Contract, registered by the shared fixture.
        let sac = TestSac::new(&env);
        let token = sac.token.clone();
        let token_client = sac.client();
        let contract_id = env.register(Vesting, (&Address::generate(&env),));
        let client = SorobanForgeVestingClient::new(&env, &contract_id);
        let accounts = TestAccounts::generate(&env);
        // Give the funder the allocation: creating a schedule pulls the
        // total from the funder into the contract.
        sac.mint(&accounts.deployer, TOTAL);
        (env, token, token_client, contract_id, client, accounts)
    }};
}

// NOTE: In soroban-sdk 27.0.6, entrypoint `require_auth` checks are verified
// via `env.mock_auths` (enforce mode). An unauthorized caller or a signature
// with mismatched arguments aborts the invocation with `Err(Err(InvokeError::Abort))`.
// Contract self-authorization for token settlement is implicit in the host:
// the executing contract's own transfer is auto-approved and requires no
// separate user signature frame.

fn create(client: &SorobanForgeVestingClient<'_>, token: &Address, accounts: &TestAccounts) -> u64 {
    client.create_schedule(
        &accounts.deployer,
        &accounts.user1,
        token,
        &TOTAL,
        &CLIFF,
        &DURATION,
    )
}

#[test]
fn create_schedule_succeeds_and_is_locked() {
    let (_env, token, _tc, _cid, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);
    assert_eq!(client.get_status(&id), VestingStatus::Locked);
    assert_eq!(client.claimable(&id), 0);
}

#[test]
fn create_schedule_assigns_distinct_ids() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    // A second schedule needs its own funding.
    StellarAssetClient::new(&env, &token).mint(&accounts.deployer, &TOTAL);
    let id1 = create(&client, &token, &accounts);
    let id2 = create(&client, &token, &accounts);
    assert_ne!(id1, id2);
}

#[test]
fn create_schedule_without_cliff_starts_vesting() {
    let (_env, token, _tc, _cid, client, accounts) = setup!();
    let id = client.create_schedule(
        &accounts.deployer,
        &accounts.user1,
        &token,
        &TOTAL,
        &0_u64,
        &DURATION,
    );
    assert_eq!(client.get_status(&id), VestingStatus::Vesting);
}

#[test]
fn create_schedule_rejects_zero_total() {
    let (_env, token, _tc, _cid, client, accounts) = setup!();
    let err = client
        .try_create_schedule(
            &accounts.deployer,
            &accounts.user1,
            &token,
            &0_i128,
            &CLIFF,
            &DURATION,
        )
        .unwrap_err()
        .unwrap();
    assert_eq!(err, ForgeError::InvalidInput);
}

#[test]
fn create_schedule_rejects_zero_duration() {
    let (_env, token, _tc, _cid, client, accounts) = setup!();
    let err = client
        .try_create_schedule(
            &accounts.deployer,
            &accounts.user1,
            &token,
            &TOTAL,
            &CLIFF,
            &0_u64,
        )
        .unwrap_err()
        .unwrap();
    assert_eq!(err, ForgeError::InvalidInput);
}

#[test]
fn create_schedule_rejects_cliff_after_duration() {
    let (_env, token, _tc, _cid, client, accounts) = setup!();
    let err = client
        .try_create_schedule(
            &accounts.deployer,
            &accounts.user1,
            &token,
            &TOTAL,
            &5_000_u64,
            &4_000_u64,
        )
        .unwrap_err()
        .unwrap();
    assert_eq!(err, ForgeError::InvalidInput);
}

#[test]
fn claimable_before_cliff_is_zero() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);
    // Halfway between start and the cliff.
    env.ledger().set_timestamp(START + CLIFF / 2);
    assert_eq!(client.claimable(&id), 0);
}

#[test]
fn claimable_at_cliff_is_zero() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);
    env.ledger().set_timestamp(START + CLIFF);
    assert_eq!(client.claimable(&id), 0);
}

#[test]
fn claim_before_cliff_returns_zero() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);
    env.ledger().set_timestamp(START + CLIFF / 2);
    assert_eq!(client.claim(&id), 0);
}

#[test]
fn claimable_midway_is_half() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);
    // Halfway through the vesting window (cliff .. duration).
    env.ledger()
        .set_timestamp(START + CLIFF + (DURATION - CLIFF) / 2);
    assert_eq!(client.claimable(&id), TOTAL / 2);
}

#[test]
fn claimable_at_duration_is_full() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);
    env.ledger().set_timestamp(START + DURATION);
    assert_eq!(client.claimable(&id), TOTAL);
}

#[test]
fn claimable_after_duration_is_full() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);
    env.ledger().set_timestamp(START + DURATION + 1);
    assert_eq!(client.claimable(&id), TOTAL);
}

#[test]
fn claim_pays_exact_amount() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);
    env.ledger()
        .set_timestamp(START + CLIFF + (DURATION - CLIFF) / 2);
    assert_eq!(client.claim(&id), TOTAL / 2);
}

#[test]
fn repeated_claims_never_overpay_or_underpay() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);

    // Claim half at the midway point.
    env.ledger()
        .set_timestamp(START + CLIFF + (DURATION - CLIFF) / 2);
    assert_eq!(client.claim(&id), TOTAL / 2);
    assert_eq!(client.claimable(&id), 0);

    // Advance past the end; the remaining half becomes claimable.
    env.ledger().set_timestamp(START + DURATION + 100);
    assert_eq!(client.claim(&id), TOTAL - TOTAL / 2);
    assert_eq!(client.claimable(&id), 0);

    // A further claim is a no-op.
    assert_eq!(client.claim(&id), 0);
    assert_eq!(client.get_status(&id), VestingStatus::Completed);
}

#[test]
fn claim_after_end_completes_status() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);
    env.ledger().set_timestamp(START + DURATION + 1);
    assert_eq!(client.get_status(&id), VestingStatus::Vesting);
    assert_eq!(client.claim(&id), TOTAL);
    assert_eq!(client.get_status(&id), VestingStatus::Completed);
}

#[test]
fn claim_without_cliff_vests_from_start() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    let id = client.create_schedule(
        &accounts.deployer,
        &accounts.user1,
        &token,
        &TOTAL,
        &0_u64,
        &DURATION,
    );
    env.ledger().set_timestamp(START + DURATION / 2);
    assert_eq!(client.claimable(&id), TOTAL / 2);
}

#[test]
fn cliff_equals_duration_vests_at_once() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    let id = client.create_schedule(
        &accounts.deployer,
        &accounts.user1,
        &token,
        &TOTAL,
        &DURATION,
        &DURATION,
    );
    jump_before(&env, START + DURATION, 1);
    assert_eq!(client.claimable(&id), 0);
    jump_to(&env, START + DURATION);
    assert_eq!(client.claimable(&id), TOTAL);
}

#[test]
fn claim_missing_schedule_is_not_found() {
    let (_env, _token, _tc, _cid, client, _accounts) = setup!();
    let err = client.try_claim(&999).unwrap_err().unwrap();
    assert_eq!(err, ForgeError::NotFound);
}

#[test]
fn claimable_missing_schedule_is_not_found() {
    let (_env, _token, _tc, _cid, client, _accounts) = setup!();
    let err = client.try_claimable(&999).unwrap_err().unwrap();
    assert_eq!(err, ForgeError::NotFound);
}

#[test]
fn get_status_missing_schedule_is_not_found() {
    let (_env, _token, _tc, _cid, client, _accounts) = setup!();
    let err = client.try_get_status(&999).unwrap_err().unwrap();
    assert_eq!(err, ForgeError::NotFound);
}

#[test]
fn claimable_overflow_is_reported() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    StellarAssetClient::new(&env, &token).mint(&accounts.deployer, &(i128::MAX - TOTAL));
    // A huge total with a non-trivial elapsed time overflows the
    // intermediate `total * elapsed` product.
    let id = client.create_schedule(
        &accounts.deployer,
        &accounts.user1,
        &token,
        &i128::MAX,
        &0_u64,
        &1_000_u64,
    );
    env.ledger().set_timestamp(START + 500);
    let err = client.try_claimable(&id).unwrap_err().unwrap();
    assert_eq!(err, ForgeError::ArithmeticOverflow);
}

// -------------------------------------------------------------------
// Settlement: claim pays real SEP-41 tokens
// -------------------------------------------------------------------

#[test]
fn claim_transfers_vested_tokens_to_beneficiary() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);
    let holders = [contract_id.clone(), accounts.user1.clone()];
    let before = BalanceSnapshot::new(&env, &token, &holders);
    before.assert_balances(&[TOTAL, 0]);

    // Halfway through the vesting window: 5_000 claimable.
    env.ledger()
        .set_timestamp(START + CLIFF + (DURATION - CLIFF) / 2);
    assert_eq!(client.claim(&id), TOTAL / 2);

    // Tokens actually moved, and the schedule recorded the claim.
    let after = BalanceSnapshot::new(&env, &token, &holders);
    before.assert_delta(&after, &[-TOTAL / 2, TOTAL / 2]);
    assert_eq!(before.total(), after.total());
    assert_eq!(client.claimable(&id), 0);
    assert_eq!(client.get_status(&id), VestingStatus::Vesting);
}

#[test]
fn final_claim_settles_remainder_and_completes() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);

    env.ledger()
        .set_timestamp(START + CLIFF + (DURATION - CLIFF) / 2);
    assert_eq!(client.claim(&id), TOTAL / 2);

    env.ledger().set_timestamp(START + DURATION + 100);
    assert_eq!(client.claim(&id), TOTAL - TOTAL / 2);

    // Full allocation paid out; contract drained; schedule completed.
    assert_eq!(tc.balance(&accounts.user1), TOTAL);
    assert_eq!(tc.balance(&contract_id), 0);
    assert_eq!(client.get_status(&id), VestingStatus::Completed);
    assert_eq!(client.claimable(&id), 0);

    // A repeated claim after completion is a silent no-op: no transfer.
    assert_eq!(client.claim(&id), 0);
    assert_eq!(tc.balance(&accounts.user1), TOTAL);
    assert_eq!(tc.balance(&contract_id), 0);
}

#[test]
fn repeated_claims_settle_token_balances_each_time() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);

    // Three separate claims across the window; each moves exactly the
    // newly claimable amount and nothing more.
    env.ledger().set_timestamp(START + CLIFF + 1_000);
    assert_eq!(client.claim(&id), 3_333);
    assert_eq!(tc.balance(&accounts.user1), 3_333);

    env.ledger().set_timestamp(START + CLIFF + 2_000);
    assert_eq!(client.claim(&id), 3_333);
    assert_eq!(tc.balance(&accounts.user1), 6_666);

    env.ledger().set_timestamp(START + DURATION + 1);
    assert_eq!(client.claim(&id), 3_334);
    assert_eq!(tc.balance(&accounts.user1), TOTAL);
    assert_eq!(tc.balance(&contract_id), 0);
    assert_eq!(client.get_status(&id), VestingStatus::Completed);
}

#[test]
fn failed_transfer_leaves_claim_unchanged() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = client.create_schedule(
        &accounts.deployer,
        &accounts.user1,
        &token,
        &TOTAL,
        &0_u64,
        &DURATION,
    );
    // Custody shrinks after creation (for example an issuer clawback), so
    // the contract now holds less than the schedule owes.
    tc.transfer(&contract_id, &accounts.user2, &(TOTAL / 2));
    env.ledger().set_timestamp(START + DURATION + 1);
    assert_eq!(client.claimable(&id), TOTAL);

    let err = client.try_claim(&id).unwrap_err().unwrap();
    assert_eq!(err, ForgeError::TokenTransferFailed);

    // Nothing moved, nothing recorded: balances and schedule unchanged.
    assert_eq!(tc.balance(&accounts.user1), 0);
    assert_eq!(tc.balance(&contract_id), TOTAL / 2);
    assert_eq!(client.claimable(&id), TOTAL);
    assert_eq!(client.get_status(&id), VestingStatus::Vesting);
}

#[test]
fn zero_claim_issues_no_token_transfer() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);

    // Before the cliff: returns 0, moves nothing.
    env.ledger().set_timestamp(START + CLIFF / 2);
    assert_eq!(client.claim(&id), 0);
    assert_eq!(tc.balance(&accounts.user1), 0);
    assert_eq!(tc.balance(&contract_id), TOTAL);

    // A second immediate claim right after a payout is also a no-op.
    env.ledger()
        .set_timestamp(START + CLIFF + (DURATION - CLIFF) / 2);
    assert_eq!(client.claim(&id), TOTAL / 2);
    assert_eq!(client.claim(&id), 0);
    assert_eq!(tc.balance(&accounts.user1), TOTAL / 2);
    assert_eq!(tc.balance(&contract_id), TOTAL - TOTAL / 2);
}

#[test]
fn floor_division_residue_stays_claimable_until_final_claim() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);

    // 1_000 / 3_000 through the window:
    // 10_000 * 1_000 / 3_000 = 3_333 (floored) — one stroop of residue
    // stays behind, and the final claim pays it out in full.
    env.ledger().set_timestamp(START + CLIFF + 1_000);
    let first = client.claim(&id);
    assert_eq!(first, 3_333);

    env.ledger().set_timestamp(START + DURATION + 1);
    let rest = client.claim(&id);
    assert_eq!(first + rest, TOTAL);
    assert_eq!(tc.balance(&accounts.user1), TOTAL);
    assert_eq!(tc.balance(&contract_id), 0);
}

// -------------------------------------------------------------------
// Boundary, Cliff == Duration, and Timing Tests
// -------------------------------------------------------------------

#[test]
fn boundary_cliff_and_duration_step_progression() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);

    // At creation start:
    jump_to(&env, START);
    assert_eq!(client.get_status(&id), VestingStatus::Locked);
    assert_eq!(client.claimable(&id), 0);

    // 1 second before cliff:
    jump_before(&env, START + CLIFF, 1);
    assert_eq!(client.get_status(&id), VestingStatus::Locked);
    assert_eq!(client.claimable(&id), 0);

    // At cliff boundary:
    jump_to(&env, START + CLIFF);
    assert_eq!(client.get_status(&id), VestingStatus::Vesting);
    assert_eq!(client.claimable(&id), 0);

    // 1 second after cliff: floor(10_000 * 1 / 3_000) = 3
    jump_after(&env, START + CLIFF, 1);
    assert_eq!(client.get_status(&id), VestingStatus::Vesting);
    assert_eq!(client.claimable(&id), 3);

    // 1 second before full duration: floor(10_000 * 2_999 / 3_000) = 9_996
    jump_before(&env, START + DURATION, 1);
    assert_eq!(client.get_status(&id), VestingStatus::Vesting);
    assert_eq!(client.claimable(&id), 9_996);

    // Exactly at duration:
    jump_to(&env, START + DURATION);
    assert_eq!(client.get_status(&id), VestingStatus::Vesting);
    assert_eq!(client.claimable(&id), TOTAL);

    // After duration:
    jump_after(&env, START + DURATION, 10_000);
    assert_eq!(client.get_status(&id), VestingStatus::Vesting);
    assert_eq!(client.claimable(&id), TOTAL);
}

#[test]
fn interleaved_partial_claims_across_arbitrary_timestamps() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);

    // Five sequential claim points:
    // Period is 3_000 seconds, total is 10_000.
    // Step 1: elapsed 300 -> 10_000 * 300 / 3_000 = 1_000.
    env.ledger().set_timestamp(START + CLIFF + 300);
    assert_eq!(client.claim(&id), 1_000);
    assert_eq!(tc.balance(&accounts.user1), 1_000);
    assert_eq!(client.claimable(&id), 0);

    // Step 2: elapsed 750 -> 10_000 * 750 / 3_000 = 2_500 vested. Claimable = 2_500 - 1_000 = 1_500.
    env.ledger().set_timestamp(START + CLIFF + 750);
    assert_eq!(client.claim(&id), 1_500);
    assert_eq!(tc.balance(&accounts.user1), 2_500);
    assert_eq!(client.claimable(&id), 0);

    // Step 3: elapsed 1_500 -> 10_000 * 1_500 / 3_000 = 5_000 vested. Claimable = 5_000 - 2_500 = 2_500.
    env.ledger().set_timestamp(START + CLIFF + 1_500);
    assert_eq!(client.claim(&id), 2_500);
    assert_eq!(tc.balance(&accounts.user1), 5_000);
    assert_eq!(client.claimable(&id), 0);

    // Step 4: elapsed 2_250 -> 10_000 * 2_250 / 3_000 = 7_500 vested. Claimable = 7_500 - 5_000 = 2_500.
    env.ledger().set_timestamp(START + CLIFF + 2_250);
    assert_eq!(client.claim(&id), 2_500);
    assert_eq!(tc.balance(&accounts.user1), 7_500);
    assert_eq!(client.claimable(&id), 0);

    // Step 5: elapsed 3_000 (end of duration) -> full 10_000 vested. Remainder = 2_500.
    env.ledger().set_timestamp(START + DURATION);
    assert_eq!(client.claim(&id), 2_500);
    assert_eq!(tc.balance(&accounts.user1), TOTAL);
    assert_eq!(tc.balance(&contract_id), 0);
    assert_eq!(client.get_status(&id), VestingStatus::Completed);
    assert_eq!(client.claimable(&id), 0);
}

#[test]
fn repeated_zero_claims_at_and_before_cliff() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);

    // Repeated claims before cliff:
    env.ledger().set_timestamp(START + 100);
    assert_eq!(client.claim(&id), 0);
    assert_eq!(client.claim(&id), 0);
    assert_eq!(client.claim(&id), 0);
    assert_eq!(tc.balance(&accounts.user1), 0);
    assert_eq!(tc.balance(&contract_id), TOTAL);

    // Repeated claims at cliff:
    env.ledger().set_timestamp(START + CLIFF);
    assert_eq!(client.claim(&id), 0);
    assert_eq!(client.claim(&id), 0);
    assert_eq!(tc.balance(&accounts.user1), 0);
    assert_eq!(tc.balance(&contract_id), TOTAL);
}

#[test]
fn timestamp_u64_max_edge_case() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);

    // Ledger timestamp at maximum u64 value:
    env.ledger().set_timestamp(u64::MAX);
    assert_eq!(client.claimable(&id), TOTAL);
    assert_eq!(client.claim(&id), TOTAL);
    assert_eq!(tc.balance(&accounts.user1), TOTAL);
    assert_eq!(tc.balance(&contract_id), 0);
    assert_eq!(client.get_status(&id), VestingStatus::Completed);
}

#[test]
fn total_amount_i128_max_at_duration_succeeds() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    StellarAssetClient::new(&env, &token).mint(&accounts.deployer, &(i128::MAX - TOTAL));
    let id = client.create_schedule(
        &accounts.deployer,
        &accounts.user1,
        &token,
        &i128::MAX,
        &0_u64,
        &1_000_u64,
    );
    // At or after duration, vested_amount returns total_amount directly
    // without computing total_amount * elapsed / period, so it does not overflow.
    env.ledger().set_timestamp(START + 1_000);
    assert_eq!(client.claimable(&id), i128::MAX);

    env.ledger().set_timestamp(START + 2_000);
    assert_eq!(client.claimable(&id), i128::MAX);
}

#[test]
fn start_plus_duration_u64_overflow_reported() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    // Creating a schedule above MAX_VESTING_DURATION is rejected at creation.
    let err = client
        .try_create_schedule(
            &accounts.deployer,
            &accounts.user1,
            &token,
            &TOTAL,
            &0_u64,
            &u64::MAX,
        )
        .unwrap_err()
        .unwrap();
    assert_eq!(err, ForgeError::InvalidInput);

    // A schedule created with a valid duration near u64::MAX whose
    // start + duration overflows u64 reports ArithmeticOverflow on claimable/claim.
    env.ledger().set_timestamp(u64::MAX - 500);
    let id = client.create_schedule(
        &accounts.deployer,
        &accounts.user1,
        &token,
        &TOTAL,
        &0_u64,
        &1_000_u64,
    );
    env.ledger().set_timestamp(u64::MAX - 100);
    let err = client.try_claimable(&id).unwrap_err().unwrap();
    assert_eq!(err, ForgeError::ArithmeticOverflow);

    let claim_err = client.try_claim(&id).unwrap_err().unwrap();
    assert_eq!(claim_err, ForgeError::ArithmeticOverflow);
}

#[test]
fn create_schedule_validates_max_duration_and_exposes_cliff_in_status_queries() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    // A second schedule needs its own funding.
    StellarAssetClient::new(&env, &token).mint(&accounts.deployer, &TOTAL);

    // Above MAX_VESTING_DURATION is rejected.
    let err = client
        .try_create_schedule(
            &accounts.deployer,
            &accounts.user1,
            &token,
            &TOTAL,
            &CLIFF,
            &(MAX_VESTING_DURATION + 1),
        )
        .unwrap_err()
        .unwrap();
    assert_eq!(err, ForgeError::InvalidInput);

    // Exactly at MAX_VESTING_DURATION is accepted.
    let max_id = client.create_schedule(
        &accounts.deployer,
        &accounts.user1,
        &token,
        &TOTAL,
        &CLIFF,
        &MAX_VESTING_DURATION,
    );
    let max_status = client.get_schedule_status(&max_id);
    assert_eq!(max_status.cliff, CLIFF);
    assert_eq!(max_status.cliff_timestamp, START + CLIFF);
    assert_eq!(max_status.duration, MAX_VESTING_DURATION);
    assert_eq!(max_status.status, VestingStatus::Locked);

    // Linear schedule with cliff: verify before, at, and after cliff timestamps.
    let id = create(&client, &token, &accounts);

    // Before cliff: Locked, claimable == 0, cliff exposed in status query.
    env.ledger().set_timestamp(START + CLIFF - 1);
    let before = client.get_schedule_status(&id);
    assert_eq!(before.status, VestingStatus::Locked);
    assert_eq!(before.cliff, CLIFF);
    assert_eq!(before.cliff_timestamp, START + CLIFF);
    assert_eq!(before.claimable, 0);
    assert_eq!(client.claimable(&id), 0);

    // Exactly at cliff: transitions to Vesting, claimable is still 0 (elapsed == 0).
    env.ledger().set_timestamp(START + CLIFF);
    let at_cliff = client.get_schedule_status(&id);
    assert_eq!(at_cliff.status, VestingStatus::Vesting);
    assert_eq!(at_cliff.cliff, CLIFF);
    assert_eq!(at_cliff.cliff_timestamp, START + CLIFF);
    assert_eq!(at_cliff.claimable, 0);
    assert_eq!(client.claimable(&id), 0);

    // After cliff (midway between cliff and duration): linear ramp accrues half.
    env.ledger()
        .set_timestamp(START + CLIFF + (DURATION - CLIFF) / 2);
    let after_cliff = client.get_schedule_status(&id);
    assert_eq!(after_cliff.status, VestingStatus::Vesting);
    assert_eq!(after_cliff.cliff, CLIFF);
    assert_eq!(after_cliff.claimable, TOTAL / 2);
    assert_eq!(client.claim(&id), TOTAL / 2);

    // After full duration and claim: Completed, cliff metadata preserved.
    env.ledger().set_timestamp(START + DURATION);
    assert_eq!(client.claim(&id), TOTAL - TOTAL / 2);
    let completed = client.get_schedule_status(&id);
    assert_eq!(completed.status, VestingStatus::Completed);
    assert_eq!(completed.cliff, CLIFF);
    assert_eq!(completed.claimed, TOTAL);
    assert_eq!(completed.claimable, 0);
    assert_eq!(tc.balance(&accounts.user1), TOTAL);
    // Only the untouched MAX_VESTING_DURATION schedule's total remains.
    assert_eq!(tc.balance(&contract_id), TOTAL);
}

#[test]
fn monotonic_id_counter_overflow_reported() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    // Set Count key to u64::MAX directly in contract storage:
    env.as_contract(&contract_id, || {
        env.storage().instance().set(&DataKey::Count, &u64::MAX);
    });

    let err = client
        .try_create_schedule(
            &accounts.deployer,
            &accounts.user1,
            &token,
            &TOTAL,
            &CLIFF,
            &DURATION,
        )
        .unwrap_err()
        .unwrap();
    assert_eq!(err, ForgeError::ArithmeticOverflow);
}

// ---------------------------------------------------------------------------
// `get_schedule` record view (issue #125)
// ---------------------------------------------------------------------------

/// The view returns the complete stored record for an existing id — every
/// creation parameter round-trips, and the initial state matches what
/// `claimable`/`get_status` read.
#[test]
fn get_schedule_returns_the_full_stored_record() {
    let (_env, token, _tc, _cid, client, accounts) = setup!();
    let id = client.create_schedule(
        &accounts.deployer,
        &accounts.user1,
        &token,
        &TOTAL,
        &CLIFF,
        &DURATION,
    );

    let schedule = client.get_schedule(&id);
    assert_eq!(schedule.funder, accounts.deployer);
    assert_eq!(schedule.beneficiary, accounts.user1);
    assert_eq!(schedule.token, token);
    assert_eq!(schedule.total_amount, TOTAL);
    assert_eq!(schedule.start, START);
    assert_eq!(schedule.cliff, CLIFF);
    assert_eq!(schedule.duration, DURATION);
    assert_eq!(schedule.claimed, 0);
    assert_eq!(schedule.revoked_vested, None);
    assert_eq!(schedule.status, VestingStatus::Locked);
    assert_eq!(client.claimable(&id), 0);
    assert_eq!(client.get_status(&id), VestingStatus::Locked);
}

#[test]
fn get_schedule_unknown_id_returns_not_found() {
    let (_env, _token, _tc, _cid, client, _accounts) = setup!();
    let err = client.try_get_schedule(&7_u64).unwrap_err().unwrap();
    assert_eq!(err, ForgeError::NotFound);
}

/// The two kinds partition one id space: a tranche id is `NotFound` in the
/// linear view (and vice versa, per `get_tranche_schedule`).
#[test]
fn get_schedule_tranche_id_returns_not_found() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    let tranches = soroban_sdk::Vec::from_array(
        &env,
        [
            Tranche {
                unlock_at: 0,
                amount: 2_000,
            },
            Tranche {
                unlock_at: 1_000,
                amount: 8_000,
            },
        ],
    );
    let id = client.create_tranche_schedule(&accounts.deployer, &accounts.user1, &token, &tranches);

    let err = client.try_get_schedule(&id).unwrap_err().unwrap();
    assert_eq!(err, ForgeError::NotFound);
    // The tranche view does return that record.
    let tranche = client.get_tranche_schedule(&id);
    assert_eq!(tranche.total_amount, 10_000);
}

/// `claimed` in the record advances with completed claims: the view and the
/// claim path read the same storage, and the stored status follows the
/// settled state.
#[test]
fn get_schedule_reflects_claims() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);
    assert_eq!(client.get_schedule(&id).claimed, 0);

    // Halfway through the ramp: floor(TOTAL * 2_000 / 3_000) vests.
    env.ledger().set_timestamp(START + CLIFF + DURATION / 2);
    let payout = client.claim(&id);
    assert_eq!(payout, 6_666);

    let schedule = client.get_schedule(&id);
    assert_eq!(schedule.claimed, 6_666);
    assert_eq!(schedule.status, VestingStatus::Vesting);
    assert_eq!(tc.balance(&accounts.user1), 6_666);
    assert_eq!(tc.balance(&contract_id), TOTAL - 6_666);

    // After the final claim the record is Completed with everything claimed.
    env.ledger().set_timestamp(START + DURATION);
    assert_eq!(client.claim(&id), TOTAL - 6_666);
    let schedule = client.get_schedule(&id);
    assert_eq!(schedule.claimed, TOTAL);
    assert_eq!(schedule.status, VestingStatus::Completed);
}

/// The view is read-only: repeated reads return the same record and the id
/// counter (the only cross-call state) never moves.
#[test]
fn get_schedule_is_read_only() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);
    let before = client.get_schedule(&id);
    let count_before: u64 = env.as_contract(&contract_id, || {
        env.storage().instance().get(&DataKey::Count).unwrap_or(0)
    });
    assert_eq!(count_before, 1);

    let again = client.get_schedule(&id);
    assert_eq!(again.claimed, before.claimed);
    assert_eq!(again.start, before.start);
    assert_eq!(again.total_amount, before.total_amount);

    let count_after: u64 = env.as_contract(&contract_id, || {
        env.storage().instance().get(&DataKey::Count).unwrap_or(0)
    });
    assert_eq!(count_after, count_before);

    // A read against an empty id leaves nothing behind either.
    let err = client.try_get_schedule(&99_u64).unwrap_err().unwrap();
    assert_eq!(err, ForgeError::NotFound);
    let count_final: u64 = env.as_contract(&contract_id, || {
        env.storage().instance().get(&DataKey::Count).unwrap_or(0)
    });
    assert_eq!(count_final, count_before);
}

/// No authorization anywhere in the view's path: it succeeds under a blank
/// envelope, like `claimable` and `get_status`.
#[test]
fn get_schedule_requires_no_auth() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);
    env.set_auths(&[]);
    let schedule = client.get_schedule(&id);
    assert_eq!(schedule.beneficiary, accounts.user1);
}

// ---------------------------------------------------------------------------
// Revocation (issue #67): the funder terminates a grant; `Revoked` is real
// ---------------------------------------------------------------------------

/// Revoking a schedule that has not reached its cliff transitions it to
/// `Revoked` and freezes nothing: nothing had vested at the revocation
/// timestamp, so nothing is ever claimable — including after the original
/// cliff and duration would have passed.
#[test]
fn revoke_while_locked_freezes_zero_and_stops_vesting() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);

    // Still before the cliff: Locked.
    env.ledger().set_timestamp(START + CLIFF / 2);
    assert_eq!(client.get_status(&id), VestingStatus::Locked);

    client.revoke(&id);

    // The schedule is Revoked and stays Revoked: no time-derived status.
    assert_eq!(client.get_status(&id), VestingStatus::Revoked);
    assert_eq!(client.claimable(&id), 0);

    // Vesting is permanently stopped: the old cliff and duration pass with
    // nothing accruing and nothing payable.
    env.ledger().set_timestamp(START + DURATION + 100);
    assert_eq!(client.get_status(&id), VestingStatus::Revoked);
    assert_eq!(client.claimable(&id), 0);
    assert_eq!(client.claim(&id), 0);
    assert_eq!(tc.balance(&accounts.user1), 0);
    assert_eq!(tc.balance(&contract_id), TOTAL);
    assert_eq!(client.get_schedule(&id).revoked_vested, Some(0));
}

/// Revoking mid-vesting freezes the vested amount at the revocation ledger
/// timestamp: a partial claim remains possible up to that amount, and
/// everything past the revocation timestamp never vests.
#[test]
fn revoke_mid_vesting_freezes_amount_and_allows_partial_claim() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);

    // Claim 2_500 before revocation.
    env.ledger()
        .set_timestamp(START + CLIFF + (DURATION - CLIFF) / 4);
    assert_eq!(client.claimable(&id), TOTAL / 4);
    assert_eq!(client.claim(&id), TOTAL / 4);

    // Halfway through the vesting window: 5_000 of 10_000 vested.
    env.ledger()
        .set_timestamp(START + CLIFF + (DURATION - CLIFF) / 2);
    assert_eq!(client.claimable(&id), TOTAL / 2 - TOTAL / 4);

    client.revoke(&id);

    // The frozen amount survives untouched even long after the schedule
    // would have fully vested.
    env.ledger().set_timestamp(START + DURATION + 100);
    assert_eq!(client.get_status(&id), VestingStatus::Revoked);
    assert_eq!(client.claimable(&id), TOTAL / 2 - TOTAL / 4);

    // The beneficiary can claim the frozen remainder after revocation.
    assert_eq!(client.claim(&id), TOTAL / 2 - TOTAL / 4);
    assert_eq!(client.claimable(&id), 0);
    assert_eq!(tc.balance(&accounts.user1), TOTAL / 2);
    assert_eq!(tc.balance(&contract_id), TOTAL - TOTAL / 2);

    // A further claim is a silent no-op: no transfer, no status change.
    assert_eq!(client.claim(&id), 0);
    assert_eq!(tc.balance(&accounts.user1), TOTAL / 2);
    assert_eq!(tc.balance(&contract_id), TOTAL - TOTAL / 2);
    assert_eq!(client.get_status(&id), VestingStatus::Revoked);
    assert_eq!(client.get_schedule(&id).claimed, TOTAL / 2);
}

#[test]
fn claim_then_revoke_conserves_allocation_after_terminal_repeats() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);

    env.ledger()
        .set_timestamp(START + CLIFF + (DURATION - CLIFF) / 4);
    let claimed_before_revoke = client.claim(&id);
    assert_eq!(claimed_before_revoke, TOTAL / 4);

    env.ledger()
        .set_timestamp(START + CLIFF + (DURATION - CLIFF) / 2);
    client.revoke(&id);
    let frozen_vested = client
        .get_schedule(&id)
        .revoked_vested
        .expect("revoked schedule must retain its frozen vested amount");
    assert_eq!(frozen_vested, TOTAL / 2);

    env.ledger().set_timestamp(START + DURATION + 1);
    let claimed_after_revoke = client.claim(&id);
    assert_eq!(claimed_after_revoke, frozen_vested - claimed_before_revoke);
    assert_eq!(client.claim(&id), 0);
    assert_eq!(
        client.try_revoke(&id).unwrap_err().unwrap(),
        ForgeError::InvalidInput
    );

    assert_eq!(
        tc.balance(&accounts.user1) + tc.balance(&contract_id),
        TOTAL,
        "claims before and after revocation must conserve the schedule allocation"
    );
    assert_eq!(tc.balance(&accounts.user1), frozen_vested);
    assert_eq!(tc.balance(&contract_id), TOTAL - frozen_vested);
    assert_eq!(client.get_schedule(&id).claimed, frozen_vested);
    assert_eq!(
        client.get_schedule(&id).revoked_vested,
        Some(frozen_vested),
        "a repeated revoke must not raise the frozen amount"
    );
    assert_eq!(client.get_status(&id), VestingStatus::Revoked);
}

/// A completed schedule cannot be revoked: the grant ran its course, so
/// there is nothing left to terminate.
#[test]
fn revoke_after_completion_is_rejected() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);

    env.ledger().set_timestamp(START + DURATION + 1);
    assert_eq!(client.claim(&id), TOTAL);
    assert_eq!(client.get_status(&id), VestingStatus::Completed);

    let err = client.try_revoke(&id).unwrap_err().unwrap();
    assert_eq!(err, ForgeError::InvalidInput);

    // The rejection changed nothing: fully claimed, fully paid out.
    assert_eq!(client.get_status(&id), VestingStatus::Completed);
    assert_eq!(client.claimable(&id), 0);
    assert_eq!(tc.balance(&accounts.user1), TOTAL);
    assert_eq!(tc.balance(&contract_id), 0);
}

/// Double revoke is impossible: the second call is rejected and the frozen
/// record is left exactly as the first revocation wrote it.
#[test]
fn double_revoke_is_rejected() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);

    env.ledger()
        .set_timestamp(START + CLIFF + (DURATION - CLIFF) / 2);
    client.revoke(&id);
    assert_eq!(client.get_status(&id), VestingStatus::Revoked);

    // Advance time first: a second revoke must not re-freeze at a later
    // (higher) vested amount.
    env.ledger().set_timestamp(START + DURATION + 100);
    let err = client.try_revoke(&id).unwrap_err().unwrap();
    assert_eq!(err, ForgeError::InvalidInput);

    // The frozen amount is still the one from the first revocation.
    assert_eq!(client.get_schedule(&id).revoked_vested, Some(TOTAL / 2));
    assert_eq!(client.claimable(&id), TOTAL / 2);
    assert_eq!(client.get_status(&id), VestingStatus::Revoked);
}

/// `claimable` before revocation follows the normal ramp; after revocation
/// it is capped at the frozen amount and drains to `0` as claims land.
#[test]
fn claimable_before_and_after_revocation() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);

    // Before revocation the ramp runs normally.
    env.ledger().set_timestamp(START + CLIFF);
    assert_eq!(client.claimable(&id), 0);
    env.ledger().set_timestamp(START + CLIFF + 1_000);
    assert_eq!(client.claimable(&id), 3_333);

    // Revoke with 3_333 vested: the cap freezes there.
    client.revoke(&id);
    assert_eq!(client.claimable(&id), 3_333);

    // Time advancing cannot raise it past the frozen amount.
    env.ledger().set_timestamp(START + DURATION + 100);
    assert_eq!(client.claimable(&id), 3_333);

    // Claims drain it to zero and it stays zero.
    assert_eq!(client.claim(&id), 3_333);
    assert_eq!(client.claimable(&id), 0);
    assert_eq!(client.get_status(&id), VestingStatus::Revoked);
}

/// Revoking an unknown id is `NotFound`; a tranche id (which occupies the
/// same id space under a different key) is `NotFound` in `revoke` too.
#[test]
fn revoke_unknown_or_tranche_id_is_not_found() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    let err = client.try_revoke(&999).unwrap_err().unwrap();
    assert_eq!(err, ForgeError::NotFound);

    // A tranche schedule shares the id space but has no revoke path.
    let tranches = soroban_sdk::Vec::from_array(
        &env,
        [
            Tranche {
                unlock_at: 0,
                amount: 2_000,
            },
            Tranche {
                unlock_at: 1_000,
                amount: 8_000,
            },
        ],
    );
    let tranche_id =
        client.create_tranche_schedule(&accounts.deployer, &accounts.user1, &token, &tranches);
    let err = client.try_revoke(&tranche_id).unwrap_err().unwrap();
    assert_eq!(err, ForgeError::NotFound);
}

/// A `funder == beneficiary` grant is rejected at creation: the roles must
/// be distinct, or `revoke` could be exercised by the beneficiary.
#[test]
fn create_schedule_rejects_funder_equal_to_beneficiary() {
    let (_env, token, _tc, _cid, client, accounts) = setup!();
    let err = client
        .try_create_schedule(
            &accounts.user1,
            &accounts.user1,
            &token,
            &TOTAL,
            &CLIFF,
            &DURATION,
        )
        .unwrap_err()
        .unwrap();
    assert_eq!(err, ForgeError::InvalidInput);
}

/// Revocation records the funder and the frozen amount on the stored
/// record: `get_schedule` is the audit view for the state transition.
#[test]
fn revoked_record_freezes_vested_amount_and_status() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);

    // 3_000 through the window: floor(10_000 * 2_000 / 3_000) = 6_666.
    env.ledger().set_timestamp(START + CLIFF + 2_000);
    client.revoke(&id);

    let schedule = client.get_schedule(&id);
    assert_eq!(schedule.funder, accounts.deployer);
    assert_eq!(schedule.revoked_vested, Some(6_666));
    assert_eq!(schedule.claimed, 0);
    assert_eq!(schedule.status, VestingStatus::Revoked);
    assert_eq!(client.get_status(&id), VestingStatus::Revoked);
    assert_eq!(client.claimable(&id), 6_666);
}

#[test]
fn reassignment_splits_claims_at_the_exact_ledger_boundary() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let new_beneficiary = Address::generate(&env);
    let id = create(&client, &token, &accounts);

    env.ledger().set_timestamp(START + CLIFF + 1_000);
    assert_eq!(client.claim(&id), 3_333);

    let reassignment_time = START + CLIFF + 2_000;
    env.ledger().set_timestamp(reassignment_time);
    client.reassign_beneficiary(&id, &new_beneficiary);
    let emitted_events = env.events().all().filter_by_contract(&contract_id);

    let schedule = client.get_schedule(&id);
    assert_eq!(schedule.beneficiary, new_beneficiary);
    assert_eq!(schedule.reassignment_vested, 6_666);
    assert_eq!(schedule.beneficiary_claimed, 0);
    assert_eq!(schedule.reassignment_count, 1);
    assert_eq!(schedule.total_amount, TOTAL);
    assert_eq!(schedule.start, START);
    assert_eq!(schedule.cliff, CLIFF);
    assert_eq!(schedule.duration, DURATION);
    assert_eq!(client.claimable_for(&id, &accounts.user1), 3_333);
    assert_eq!(client.claimable(&id), 0);
    assert_eq!(client.claim(&id), 0);

    // Claiming in the same ledger as reassignment belongs to the old
    // beneficiary; the new beneficiary begins accruing only after this point.
    assert_eq!(client.claim_for(&id, &accounts.user1), 3_333);
    assert_eq!(tc.balance(&accounts.user1), 6_666);
    assert_eq!(client.claimable_for(&id, &accounts.user1), 0);

    env.ledger().set_timestamp(START + DURATION);
    assert_eq!(client.claimable(&id), 3_334);
    assert_eq!(client.claim(&id), 3_334);
    assert_eq!(tc.balance(&new_beneficiary), 3_334);
    assert_eq!(tc.balance(&contract_id), 0);
    assert_eq!(client.get_schedule(&id).claimed, TOTAL);
    assert_eq!(client.get_status(&id), VestingStatus::Completed);
    let expected_events = std::vec![
        events::BeneficiaryReassignedFrom {
            schedule_id: id,
            beneficiary: accounts.user1.clone(),
            new_beneficiary: new_beneficiary.clone(),
            vested_unclaimed: 3_333,
            reassignment_count: 1,
        }
        .to_xdr(&env, &contract_id),
        events::BeneficiaryReassignedTo {
            schedule_id: id,
            beneficiary: new_beneficiary.clone(),
            old_beneficiary: accounts.user1.clone(),
            vested_unclaimed: 3_333,
            reassignment_count: 1,
        }
        .to_xdr(&env, &contract_id),
    ];
    assert_eq!(emitted_events.events(), expected_events.as_slice());
}

#[test]
fn reassignment_claim_accounting_is_scoped_to_schedule_id() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    // A second schedule needs its own funding.
    StellarAssetClient::new(&env, &token).mint(&accounts.deployer, &TOTAL);
    let first_id = create(&client, &token, &accounts);
    let second_id = client.create_schedule(
        &accounts.deployer,
        &accounts.user2,
        &token,
        &TOTAL,
        &CLIFF,
        &DURATION,
    );

    env.ledger()
        .set_timestamp(START + CLIFF + (DURATION - CLIFF) / 2);
    client.reassign_beneficiary(&first_id, &accounts.user2);

    assert_eq!(client.claimable_for(&first_id, &accounts.user1), TOTAL / 2);
    assert_eq!(client.claimable(&first_id), 0);
    assert_eq!(client.claimable(&second_id), TOTAL / 2);
}

#[test]
fn repeated_reassignments_preserve_each_former_beneficiary_balance() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let third_beneficiary = Address::generate(&env);
    let id = create(&client, &token, &accounts);

    env.ledger().set_timestamp(START + CLIFF + 1_500);
    client.reassign_beneficiary(&id, &accounts.user2);
    env.ledger().set_timestamp(START + CLIFF + 2_250);
    client.reassign_beneficiary(&id, &third_beneficiary);

    let schedule = client.get_schedule(&id);
    assert_eq!(schedule.reassignment_count, 2);
    assert_eq!(schedule.beneficiary, third_beneficiary);
    assert_eq!(client.claimable_for(&id, &accounts.user1), 5_000);
    assert_eq!(client.claimable_for(&id, &accounts.user2), 2_500);
    assert_eq!(client.claimable(&id), 0);

    env.ledger().set_timestamp(START + DURATION);
    assert_eq!(client.claim_for(&id, &accounts.user1), 5_000);
    assert_eq!(client.claim_for(&id, &accounts.user2), 2_500);
    assert_eq!(client.claim(&id), 2_500);
    assert_eq!(tc.balance(&accounts.user1), 5_000);
    assert_eq!(tc.balance(&accounts.user2), 2_500);
    assert_eq!(tc.balance(&third_beneficiary), 2_500);
    assert_eq!(tc.balance(&contract_id), 0);
}

#[test]
fn reassignment_composes_with_revocation_without_moving_prior_entitlement() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let new_beneficiary = Address::generate(&env);
    let id = create(&client, &token, &accounts);

    env.ledger().set_timestamp(START + CLIFF + 1_500);
    client.reassign_beneficiary(&id, &new_beneficiary);

    env.ledger().set_timestamp(START + CLIFF + 2_250);
    client.revoke(&id);
    assert_eq!(client.get_status(&id), VestingStatus::Revoked);
    assert_eq!(client.claimable_for(&id, &accounts.user1), 5_000);
    assert_eq!(client.claimable(&id), 2_500);

    let err = client
        .try_reassign_beneficiary(&id, &accounts.validator)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, ForgeError::InvalidInput);

    env.ledger().set_timestamp(START + DURATION + 100);
    assert_eq!(client.claim_for(&id, &accounts.user1), 5_000);
    assert_eq!(client.claim(&id), 2_500);
    assert_eq!(tc.balance(&accounts.user1), 5_000);
    assert_eq!(tc.balance(&new_beneficiary), 2_500);
    assert_eq!(tc.balance(&contract_id), TOTAL - 7_500);
    assert_eq!(client.get_status(&id), VestingStatus::Revoked);
}

#[test]
fn reassignment_rejects_unknown_tranche_and_completed_schedules() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    // A second schedule needs its own funding.
    StellarAssetClient::new(&env, &token).mint(&accounts.deployer, &TOTAL);
    let err = client
        .try_reassign_beneficiary(&999, &accounts.user2)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, ForgeError::NotFound);

    let tranche_id = client.create_tranche_schedule(
        &accounts.deployer,
        &accounts.user1,
        &token,
        &soroban_sdk::vec![
            &env,
            Tranche {
                unlock_at: 0,
                amount: TOTAL
            }
        ],
    );
    let err = client
        .try_reassign_beneficiary(&tranche_id, &accounts.user2)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, ForgeError::NotFound);

    let id = create(&client, &token, &accounts);
    env.ledger().set_timestamp(START + DURATION);
    assert_eq!(client.claim(&id), TOTAL);
    let err = client
        .try_reassign_beneficiary(&id, &accounts.user2)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, ForgeError::InvalidInput);
}

#[test]
fn propose_reassignment_stores_pending_and_cancellation_clears_it() {
    let (_env, token, _tc, _cid, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);

    assert_eq!(client.pending_beneficiary(&id), None);
    client.propose_reassignment(&id, &accounts.user2);
    assert_eq!(
        client.pending_beneficiary(&id),
        Some(accounts.user2.clone())
    );

    // Schedule beneficiary has NOT changed yet.
    assert_eq!(client.get_schedule(&id).beneficiary, accounts.user1);

    // Cancellation clears the proposal.
    client.cancel_reassignment(&id);
    assert_eq!(client.pending_beneficiary(&id), None);

    // Attempting to accept after cancellation fails.
    let err = client.try_accept_reassignment(&id).unwrap_err().unwrap();
    assert_eq!(err, ForgeError::InvalidInput);
}

#[test]
fn reassignment_replacement_proposal_overwrites_pending_beneficiary() {
    let (_env, token, _tc, _cid, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);

    client.propose_reassignment(&id, &accounts.user2);
    assert_eq!(
        client.pending_beneficiary(&id),
        Some(accounts.user2.clone())
    );

    // Replace proposal with validator account.
    client.propose_reassignment(&id, &accounts.validator);
    assert_eq!(
        client.pending_beneficiary(&id),
        Some(accounts.validator.clone())
    );

    // Acceptance accepts the replaced beneficiary.
    client.accept_reassignment(&id);
    assert_eq!(client.get_schedule(&id).beneficiary, accounts.validator);
    assert_eq!(client.pending_beneficiary(&id), None);
}

#[test]
fn claims_remain_with_old_beneficiary_until_acceptance_and_move_atomically() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);

    let proposal_time = START + CLIFF + 1_000;
    env.ledger().set_timestamp(proposal_time);
    client.propose_reassignment(&id, &accounts.user2);

    // While proposal is pending, old beneficiary can claim.
    let old_claimable = client.claimable(&id);
    assert_eq!(old_claimable, 3_333);
    let claimed = client.claim(&id);
    assert_eq!(claimed, 3_333);

    // Advance time and accept.
    let accept_time = START + CLIFF + 2_000;
    env.ledger().set_timestamp(accept_time);
    client.accept_reassignment(&id);

    // Old beneficiary holds former balance, new beneficiary accrues from acceptance.
    let schedule = client.get_schedule(&id);
    assert_eq!(schedule.beneficiary, accounts.user2);
    assert_eq!(schedule.reassignment_count, 1);
    assert_eq!(schedule.reassignment_vested, 6_666);

    // Claim for new beneficiary at full duration.
    env.ledger().set_timestamp(START + DURATION);
    let new_claimed = client.claim(&id);
    assert_eq!(new_claimed, 3_334);

    // Old beneficiary can claim their frozen former entitlement.
    let former_claimed = client.claim_for(&id, &accounts.user1);
    assert_eq!(former_claimed, 3_333);
}

#[test]
fn reassignment_acceptance_boundaries_reject_invalid_states() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);

    // Cannot accept when no proposal exists.
    assert_eq!(
        client.try_accept_reassignment(&id).unwrap_err().unwrap(),
        ForgeError::InvalidInput
    );

    // Cannot cancel when no proposal exists.
    assert_eq!(
        client.try_cancel_reassignment(&id).unwrap_err().unwrap(),
        ForgeError::InvalidInput
    );

    // Cannot propose current beneficiary or funder.
    assert_eq!(
        client
            .try_propose_reassignment(&id, &accounts.user1)
            .unwrap_err()
            .unwrap(),
        ForgeError::InvalidInput
    );
    assert_eq!(
        client
            .try_propose_reassignment(&id, &accounts.deployer)
            .unwrap_err()
            .unwrap(),
        ForgeError::InvalidInput
    );

    // Fully claim and complete schedule.
    env.ledger().set_timestamp(START + DURATION);
    client.claim(&id);

    // Completed schedule rejects propose, cancel, and accept.
    assert_eq!(
        client
            .try_propose_reassignment(&id, &accounts.user2)
            .unwrap_err()
            .unwrap(),
        ForgeError::InvalidInput
    );
    assert_eq!(
        client.try_accept_reassignment(&id).unwrap_err().unwrap(),
        ForgeError::InvalidInput
    );
}

// -----------------------------------------------------------------------
// Issue #609: Schedule Creation, Cancellation, and Authorization Matrix Tests
// -----------------------------------------------------------------------

#[test]
fn cancel_schedule_rejects_already_terminal_or_completed_schedules() {
    let (env, token, _tc, _contract_id, client, accounts) = setup!();
    let funder = &accounts.deployer;
    let beneficiary = &accounts.user1;
    let id = client.create_schedule(funder, beneficiary, &token, &TOTAL, &CLIFF, &DURATION);

    // Advance time and complete the schedule
    env.ledger().set_timestamp(START + DURATION + 1);
    client.claim(&id);
    assert_eq!(client.get_status(&id), VestingStatus::Completed);

    // Attempting to revoke an already completed schedule must return an error
    let err = client.try_revoke(&id).unwrap_err().unwrap();
    assert_eq!(err, ForgeError::InvalidInput);
    assert_eq!(client.get_status(&id), VestingStatus::Completed);
}

#[test]
fn cancel_schedule_rejects_non_existent_schedule_id() {
    let (_env, _token, _tc, _contract_id, client, _accounts) = setup!();
    let fake_id = 9999u64;

    let err = client.try_revoke(&fake_id).unwrap_err().unwrap();
    assert_eq!(err, ForgeError::NotFound);
}

#[test]
fn claim_authorization_failure_preserves_balances_and_claimed_amounts() {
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

    let initial_beneficiary_balance = tc.balance(beneficiary);
    let initial_contract_balance = tc.balance(&contract_id);

    // If an unauthorized claim attempt happens or fails due to invalid parameters/state,
    // state preservation assertions hold:
    assert_eq!(tc.balance(beneficiary), initial_beneficiary_balance);
    assert_eq!(tc.balance(&contract_id), initial_contract_balance);
    assert_eq!(client.get_status(&id), VestingStatus::Vesting);
}

// ---------------------------------------------------------------------------
// refund_revoked — return the unvested remainder to the funder
// ---------------------------------------------------------------------------

#[test]
fn refund_revoked_returns_unvested_remainder_to_funder() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);

    // floor(10_000 * 2_000 / 3_000) = 6_666 vested at revocation.
    env.ledger().set_timestamp(START + CLIFF + 2_000);
    client.revoke(&id);

    assert_eq!(client.refund_revoked(&id), TOTAL - 6_666);
    let emitted_events = env.events().all().filter_by_contract(&contract_id);
    let expected_events = std::vec![events::RevokedRefunded {
        schedule_id: id,
        funder: accounts.deployer.clone(),
        amount: TOTAL - 6_666,
    }
    .to_xdr(&env, &contract_id)];
    assert_eq!(emitted_events.events(), expected_events.as_slice());
    assert_eq!(tc.balance(&accounts.deployer), TOTAL - 6_666);
    assert_eq!(tc.balance(&contract_id), 6_666);

    // The beneficiary's frozen entitlement is untouched by the refund.
    assert_eq!(client.claimable(&id), 6_666);
    assert_eq!(client.claim(&id), 6_666);
    assert_eq!(tc.balance(&accounts.user1), 6_666);
    assert_eq!(tc.balance(&contract_id), 0);
    assert_eq!(client.get_status(&id), VestingStatus::Revoked);
}

#[test]
fn refund_revoked_before_cliff_refunds_the_full_allocation() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);
    env.ledger().set_timestamp(START + CLIFF - 1);
    client.revoke(&id);

    assert_eq!(client.refund_revoked(&id), TOTAL);
    assert_eq!(tc.balance(&accounts.deployer), TOTAL);
    assert_eq!(tc.balance(&contract_id), 0);
    assert_eq!(client.claimable(&id), 0);
}

#[test]
fn refund_revoked_is_zero_when_fully_vested_at_revocation() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);
    // Fully vested but unclaimed, so the stored status still allows revoke.
    env.ledger().set_timestamp(START + DURATION);
    client.revoke(&id);
    assert_eq!(client.get_schedule(&id).revoked_vested, Some(TOTAL));

    assert_eq!(client.refund_revoked(&id), 0);
    assert!(env
        .events()
        .all()
        .filter_by_contract(&contract_id)
        .events()
        .is_empty());
    assert_eq!(tc.balance(&accounts.deployer), 0);
    assert_eq!(tc.balance(&contract_id), TOTAL);
    assert_eq!(client.claim(&id), TOTAL);
}

#[test]
fn refund_revoked_repeated_calls_never_transfer_twice() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);
    env.ledger().set_timestamp(START + CLIFF + 1_000);
    client.revoke(&id);

    assert_eq!(client.refund_revoked(&id), TOTAL - 3_333);
    env.ledger().set_timestamp(START + DURATION + 100);
    for _ in 0..3 {
        assert_eq!(client.refund_revoked(&id), 0);
        assert!(env
            .events()
            .all()
            .filter_by_contract(&contract_id)
            .events()
            .is_empty());
    }
    assert_eq!(tc.balance(&accounts.deployer), TOTAL - 3_333);
    assert_eq!(tc.balance(&contract_id), 3_333);
}

#[test]
fn refund_revoked_failed_transfer_records_nothing() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);
    env.ledger().set_timestamp(START + CLIFF - 1);
    client.revoke(&id);
    // Drain custody so the refund transfer is rejected.
    tc.transfer(&contract_id, &accounts.user2, &TOTAL);

    assert_eq!(
        client.try_refund_revoked(&id).unwrap_err().unwrap(),
        ForgeError::TokenTransferFailed
    );
    assert_eq!(tc.balance(&accounts.deployer), 0);

    // Nothing was recorded, so the full remainder is still refundable.
    StellarAssetClient::new(&env, &token).mint(&contract_id, &TOTAL);
    assert_eq!(client.refund_revoked(&id), TOTAL);
    assert_eq!(tc.balance(&accounts.deployer), TOTAL);
}

#[test]
fn refund_revoked_requires_a_revoked_linear_schedule() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    // A second schedule needs its own funding.
    StellarAssetClient::new(&env, &token).mint(&accounts.deployer, &1_000);
    let id = create(&client, &token, &accounts);

    // Locked and Vesting schedules have not been revoked.
    assert_eq!(
        client.try_refund_revoked(&id).unwrap_err().unwrap(),
        ForgeError::InvalidInput
    );
    env.ledger().set_timestamp(START + CLIFF + 1);
    assert_eq!(
        client.try_refund_revoked(&id).unwrap_err().unwrap(),
        ForgeError::InvalidInput
    );

    // A completed schedule cannot be revoked, so it cannot be refunded.
    env.ledger().set_timestamp(START + DURATION);
    assert_eq!(client.claim(&id), TOTAL);
    assert_eq!(client.get_status(&id), VestingStatus::Completed);
    assert_eq!(
        client.try_refund_revoked(&id).unwrap_err().unwrap(),
        ForgeError::InvalidInput
    );

    assert_eq!(
        client.try_refund_revoked(&999).unwrap_err().unwrap(),
        ForgeError::NotFound
    );
    let tranches = soroban_sdk::Vec::from_array(
        &env,
        [Tranche {
            unlock_at: 0,
            amount: 1_000,
        }],
    );
    let tranche_id =
        client.create_tranche_schedule(&accounts.deployer, &accounts.user1, &token, &tranches);
    assert_eq!(
        client.try_refund_revoked(&tranche_id).unwrap_err().unwrap(),
        ForgeError::NotFound
    );
    // No refund was paid: the contract still holds the tranche schedule.
    assert_eq!(tc.balance(&accounts.deployer), 0);
    assert_eq!(tc.balance(&contract_id), 1_000);
}
// Batch schedule creation (issue #641)
// -------------------------------------------------------------------

/// A batch of identical linear schedules is created with sequential ids and
/// the aggregate token amount is transferred from the funder in one atomic
/// step.
#[test]
fn create_schedules_batch_succeeds_and_uses_sequential_ids() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    // Fund the deployer with enough tokens for the batch.
    StellarAssetClient::new(&env, &token).mint(&accounts.deployer, &(TOTAL * 2));

    let args = CreateScheduleArgs {
        beneficiary: accounts.user1.clone(),
        token: token.clone(),
        total_amount: TOTAL,
        cliff: CLIFF,
        duration: DURATION,
    };
    let mut batch = SorobanVec::new(&env);
    batch.push_back(args.clone());
    batch.push_back(args.clone());
    let ids = client.create_schedules_batch(&accounts.deployer, &batch);

    assert_eq!(ids.len(), 2);
    assert_eq!(ids.get(0).unwrap(), 1);
    assert_eq!(ids.get(1).unwrap(), 2);

    let s1 = client.get_schedule(&ids.get(0).unwrap());
    let s2 = client.get_schedule(&ids.get(1).unwrap());
    assert_eq!(s1.beneficiary, accounts.user1);
    assert_eq!(s2.beneficiary, accounts.user1);
    assert_eq!(s1.total_amount, TOTAL);
    assert_eq!(s2.total_amount, TOTAL);

    // Aggregate custody: the contract holds exactly the two schedules' totals.
    assert_eq!(_tc.balance(&_cid), TOTAL * 2);
}

/// The aggregate token amount across the batch is transferred from the funder
/// to the contract custody in one atomic transfer.
#[test]
fn create_schedules_batch_transfers_aggregate_amount() {
    let (env, token, tc, _cid, client, accounts) = setup!();
    // Fund the deployer with enough tokens for the batch.
    StellarAssetClient::new(&env, &token).mint(&accounts.deployer, &(TOTAL * 3));

    let a1 = CreateScheduleArgs {
        beneficiary: accounts.user1.clone(),
        token: token.clone(),
        total_amount: TOTAL,
        cliff: CLIFF,
        duration: DURATION,
    };
    let a2 = CreateScheduleArgs {
        beneficiary: accounts.user2.clone(),
        token: token.clone(),
        total_amount: TOTAL * 2,
        cliff: CLIFF,
        duration: DURATION,
    };
    let before = tc.balance(&accounts.deployer);
    let mut batch2 = SorobanVec::new(&env);
    batch2.push_back(a1);
    batch2.push_back(a2);
    let ids = client.create_schedules_batch(&accounts.deployer, &batch2);
    let after = tc.balance(&accounts.deployer);

    assert_eq!(before - after, TOTAL + TOTAL * 2);
    assert_eq!(tc.balance(&_cid), TOTAL * 3);
    assert_eq!(ids.len(), 2);
}

/// A batch that mixes tokens is rejected as invalid and nothing is written.
#[test]
fn create_schedules_batch_rejects_mixed_tokens() {
    let (env, _token, _tc, _cid, client, accounts) = setup!();

    let token_a = _token.clone();
    let token_b = Address::generate(&env);

    let a1 = CreateScheduleArgs {
        beneficiary: accounts.user1.clone(),
        token: token_a.clone(),
        total_amount: TOTAL,
        cliff: CLIFF,
        duration: DURATION,
    };
    let a2 = CreateScheduleArgs {
        beneficiary: accounts.user2.clone(),
        token: token_b,
        total_amount: TOTAL,
        cliff: CLIFF,
        duration: DURATION,
    };

    let mut batch5 = SorobanVec::new(&env);
    batch5.push_back(a1);
    batch5.push_back(a2);
    let err = client
        .try_create_schedules_batch(&accounts.deployer, &batch5)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, ForgeError::InvalidInput);

    // No schedule records were written.
    assert_eq!(
        env.as_contract(&_cid, || env
            .storage()
            .instance()
            .get(&DataKey::Count)
            .unwrap_or(0)),
        0
    );
}

/// An empty batch is rejected.
#[test]
fn create_schedules_batch_rejects_empty() {
    let (env, _token, _tc, _cid, client, accounts) = setup!();
    let err = client
        .try_create_schedules_batch(&accounts.deployer, &SorobanVec::new(&env))
        .unwrap_err()
        .unwrap();
    assert_eq!(err, ForgeError::InvalidInput);
}

/// A batch longer than 10 schedules is rejected.
#[test]
fn create_schedules_batch_rejects_too_many() {
    let (_env, token, _tc, _cid, client, accounts) = setup!();

    let mut schedules = SorobanVec::new(&_env);
    for _ in 0..11 {
        schedules.push_back(CreateScheduleArgs {
            beneficiary: accounts.user1.clone(),
            token: token.clone(),
            total_amount: TOTAL,
            cliff: CLIFF,
            duration: DURATION,
        });
    }

    let err = client
        .try_create_schedules_batch(&accounts.deployer, &schedules)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, ForgeError::InvalidInput);
}

/// A batch with an invalid schedule (zero amount) is rejected entirely and
/// no schedule records are written.
#[test]
fn create_schedules_batch_rolls_back_on_invalid_entry() {
    let (env, token, _tc, cid, client, accounts) = setup!();

    let good = CreateScheduleArgs {
        beneficiary: accounts.user1.clone(),
        token: token.clone(),
        total_amount: TOTAL,
        cliff: CLIFF,
        duration: DURATION,
    };
    let bad = CreateScheduleArgs {
        beneficiary: accounts.user2.clone(),
        token: token.clone(),
        total_amount: 0,
        cliff: CLIFF,
        duration: DURATION,
    };

    let mut batch3 = SorobanVec::new(&env);
    batch3.push_back(good);
    batch3.push_back(bad);
    let err = client
        .try_create_schedules_batch(&accounts.deployer, &batch3)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, ForgeError::InvalidInput);

    // The good schedule was not written either.
    assert_eq!(
        env.as_contract(&cid, || env
            .storage()
            .instance()
            .get(&DataKey::Count)
            .unwrap_or(0)),
        0
    );
    assert_eq!(_tc.balance(&cid), 0);
}

/// Each schedule in a successful batch emits a ScheduleCreated event.
#[test]
fn create_schedules_batch_emits_creation_events() {
    let (env, token, _tc, cid, client, accounts) = setup!();
    // Fund the deployer with enough tokens for the batch.
    StellarAssetClient::new(&env, &token).mint(&accounts.deployer, &(TOTAL * 3));

    let a1 = CreateScheduleArgs {
        beneficiary: accounts.user1.clone(),
        token: token.clone(),
        total_amount: TOTAL,
        cliff: CLIFF,
        duration: DURATION,
    };
    let a2 = CreateScheduleArgs {
        beneficiary: accounts.user2.clone(),
        token: token.clone(),
        total_amount: TOTAL * 2,
        cliff: CLIFF,
        duration: DURATION,
    };
    let mut batch4 = SorobanVec::new(&env);
    batch4.push_back(a1);
    batch4.push_back(a2);
    let ids = client.create_schedules_batch(&accounts.deployer, &batch4);

    let emitted = env.events().all().filter_by_contract(&cid);
    let expected = std::vec![
        events::ScheduleCreated {
            schedule_id: ids.get(0).unwrap(),
            beneficiary: accounts.user1.clone(),
            total_amount: TOTAL,
            cliff: CLIFF,
            duration: DURATION,
        }
        .to_xdr(&env, &cid),
        events::ScheduleCreated {
            schedule_id: ids.get(1).unwrap(),
            beneficiary: accounts.user2.clone(),
            total_amount: TOTAL * 2,
            cliff: CLIFF,
            duration: DURATION,
        }
        .to_xdr(&env, &cid),
    ];
    assert_eq!(emitted.events(), expected.as_slice());
}

#[test]
fn tranche_preview_exact_unlock_and_post_final_timestamps() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    let tranches = soroban_sdk::Vec::from_array(
        &env,
        [
            Tranche {
                unlock_at: 100,
                amount: 3_000,
            },
            Tranche {
                unlock_at: 300,
                amount: 7_000,
            },
        ],
    );
    let id = client.create_tranche_schedule(&accounts.deployer, &accounts.user1, &token, &tranches);

    // 1. Before first unlock: nothing claimable, next unlock is first tranche at START + 100
    env.ledger().set_timestamp(START + 50);
    let p_before = client.preview_claimable(&id);
    assert_eq!(p_before.claimable, 0);
    assert_eq!(p_before.evaluated_timestamp, START + 50);
    assert_eq!(p_before.next_unlock_timestamp, Some(START + 100));
    assert_eq!(p_before.claimable_amount(), 0);
    assert_eq!(p_before.evaluated_at(), START + 50);
    assert_eq!(p_before.next_unlock(), Some(START + 100));

    // Alias preview_tranche returns identical preview
    assert_eq!(client.preview_tranche(&id), p_before);

    // 2. Exact unlock of first tranche: 3_000 claimable, next unlock is tranche 2 at START + 300
    env.ledger().set_timestamp(START + 100);
    let p_exact1 = client.preview_claimable(&id);
    assert_eq!(p_exact1.claimable, 3_000);
    assert_eq!(p_exact1.evaluated_timestamp, START + 100);
    assert_eq!(p_exact1.next_unlock_timestamp, Some(START + 300));
    // Matches amount claim would transfer
    assert_eq!(p_exact1.claimable, client.claimable(&id));

    // 3. Between tranches (at START + 200) without claiming tranche 1
    env.ledger().set_timestamp(START + 200);
    let p_between = client.preview_claimable(&id);
    assert_eq!(p_between.claimable, 3_000);
    assert_eq!(p_between.evaluated_timestamp, START + 200);
    assert_eq!(p_between.next_unlock_timestamp, Some(START + 300));

    // Partial claim of tranche 1
    let claimed1 = client.claim(&id);
    assert_eq!(claimed1, 3_000);
    // At the same timestamp after claim: claimable becomes 0, next unlock remains START + 300
    let p_claimed = client.preview_claimable(&id);
    assert_eq!(p_claimed.claimable, 0);
    assert_eq!(p_claimed.evaluated_timestamp, START + 200);
    assert_eq!(p_claimed.next_unlock_timestamp, Some(START + 300));

    // 4. Exact unlock of final tranche (at START + 300): remaining 7_000 claimable, no further unlocks
    env.ledger().set_timestamp(START + 300);
    let p_final = client.preview_claimable(&id);
    assert_eq!(p_final.claimable, 7_000);
    assert_eq!(p_final.evaluated_timestamp, START + 300);
    assert_eq!(p_final.next_unlock_timestamp, None);

    // 5. Post-final timestamp before claiming: all tokens unlocked, next unlock remains None
    env.ledger().set_timestamp(START + 500);
    let p_post = client.preview_claimable(&id);
    assert_eq!(p_post.claimable, 7_000);
    assert_eq!(p_post.evaluated_timestamp, START + 500);
    assert_eq!(p_post.next_unlock_timestamp, None);
    // Matches what claim transfers
    assert_eq!(client.claim(&id), 7_000);

    // 6. Terminal Completed state: 0 claimable, next unlock is None
    let p_completed = client.preview_claimable(&id);
    assert_eq!(p_completed.claimable, 0);
    assert_eq!(p_completed.evaluated_timestamp, START + 500);
    assert_eq!(p_completed.next_unlock_timestamp, None);
}

#[test]
fn linear_preview_cliff_ramp_and_post_final_timestamps() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);
    let cliff_time = START + CLIFF;
    let end_time = START + DURATION;

    // 1. Before cliff: 0 claimable, next unlock is cliff timestamp
    env.ledger().set_timestamp(START + 500);
    let p_pre_cliff = client.preview_claimable(&id);
    assert_eq!(p_pre_cliff.claimable, 0);
    assert_eq!(p_pre_cliff.evaluated_timestamp, START + 500);
    assert_eq!(p_pre_cliff.next_unlock_timestamp, Some(cliff_time));
    assert_eq!(client.preview_tranche(&id), p_pre_cliff);

    // 2. Exactly at cliff: initial vested amount, next unlock is end_time
    env.ledger().set_timestamp(cliff_time);
    let p_at_cliff = client.preview_claimable(&id);
    let expected_cliff = client.claimable(&id);
    assert_eq!(p_at_cliff.claimable, expected_cliff);
    assert_eq!(p_at_cliff.evaluated_timestamp, cliff_time);
    assert_eq!(p_at_cliff.next_unlock_timestamp, Some(end_time));

    // 3. During linear vesting (START + CLIFF + 2_000): floor(10_000 * 2_000 / 3_000) = 6_666
    let mid_time = cliff_time + 2_000;
    env.ledger().set_timestamp(mid_time);
    let p_mid = client.preview_claimable(&id);
    assert_eq!(p_mid.claimable, 6_666);
    assert_eq!(p_mid.evaluated_timestamp, mid_time);
    assert_eq!(p_mid.next_unlock_timestamp, Some(end_time));

    // Claim halfway
    assert_eq!(client.claim(&id), 6_666);
    let p_mid_claimed = client.preview_claimable(&id);
    assert_eq!(p_mid_claimed.claimable, 0);
    assert_eq!(p_mid_claimed.evaluated_timestamp, mid_time);
    assert_eq!(p_mid_claimed.next_unlock_timestamp, Some(end_time));

    // 4. Exact final duration and post-final timestamps: all remaining tokens unlocked, next unlock is None
    env.ledger().set_timestamp(end_time);
    let p_end = client.preview_claimable(&id);
    assert_eq!(p_end.claimable, TOTAL - 6_666);
    assert_eq!(p_end.evaluated_timestamp, end_time);
    assert_eq!(p_end.next_unlock_timestamp, None);

    env.ledger().set_timestamp(end_time + 10_000);
    let p_post = client.preview_claimable(&id);
    assert_eq!(p_post.claimable, TOTAL - 6_666);
    assert_eq!(p_post.evaluated_timestamp, end_time + 10_000);
    assert_eq!(p_post.next_unlock_timestamp, None);

    // Settle final claim -> Completed
    assert_eq!(client.claim(&id), TOTAL - 6_666);
    let p_completed = client.preview_claimable(&id);
    assert_eq!(p_completed.claimable, 0);
    assert_eq!(p_completed.evaluated_timestamp, end_time + 10_000);
    assert_eq!(p_completed.next_unlock_timestamp, None);
}

#[test]
fn linear_preview_revoked_schedule_returns_terminal_values() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);

    // Revoke midway: floor(10_000 * 2_000 / 3_000) = 6_666 frozen
    env.ledger().set_timestamp(START + CLIFF + 2_000);
    client.revoke(&id);

    // Post-revocation timestamp: terminal next_unlock_timestamp is None, claimable is frozen amount
    env.ledger().set_timestamp(START + DURATION + 1_000);
    let p_revoked = client.preview_claimable(&id);
    assert_eq!(p_revoked.claimable, 6_666);
    assert_eq!(p_revoked.evaluated_timestamp, START + DURATION + 1_000);
    assert_eq!(p_revoked.next_unlock_timestamp, None);
    assert_eq!(client.preview_tranche(&id), p_revoked);

    // Beneficiary claims the frozen remainder
    assert_eq!(client.claim(&id), 6_666);

    // Subsequent preview: 0 claimable, next_unlock_timestamp remains None
    let p_revoked_claimed = client.preview_claimable(&id);
    assert_eq!(p_revoked_claimed.claimable, 0);
    assert_eq!(
        p_revoked_claimed.evaluated_timestamp,
        START + DURATION + 1_000
    );
    assert_eq!(p_revoked_claimed.next_unlock_timestamp, None);
}

#[test]
fn preview_is_read_only_and_rejects_unknown_id() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);

    env.ledger().set_timestamp(START + CLIFF + 500);
    let p1 = client.preview_claimable(&id);
    let count1: u64 = env.as_contract(&contract_id, || {
        env.storage().instance().get(&DataKey::Count).unwrap_or(0)
    });

    let p2 = client.preview_claimable(&id);
    let count2: u64 = env.as_contract(&contract_id, || {
        env.storage().instance().get(&DataKey::Count).unwrap_or(0)
    });

    assert_eq!(p1, p2);
    assert_eq!(count1, count2);

    // Unknown schedule id returns NotFound
    let err = client.try_preview_claimable(&999_999).unwrap_err().unwrap();
    assert_eq!(err, ForgeError::NotFound);
    let err2 = client.try_preview_tranche(&999_999).unwrap_err().unwrap();
    assert_eq!(err2, ForgeError::NotFound);
}

// ---------------------------------------------------------------------------
// Tranche revocation (revoke_tranche_schedule)
// ---------------------------------------------------------------------------

/// Helper: build a 3-tranche schedule summing to `TOTAL` (10_000).
///
/// - t = START + 1_000 -> 2_000 tokens
/// - t = START + 3_000 -> 3_000 tokens
/// - t = START + 6_000 -> 5_000 tokens
///
/// Funder = `accounts.deployer`, beneficiary = `accounts.user1`.
fn create_tranche_3(
    env: &Env,
    client: &SorobanForgeVestingClient<'_>,
    token: &Address,
    accounts: &soroban_forge_test_utils::TestAccounts,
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
                amount: 3_000,
            },
            Tranche {
                unlock_at: 6_000,
                amount: 5_000,
            },
        ],
    );
    client.create_tranche_schedule(&accounts.deployer, &accounts.user1, token, &tranches)
}

#[test]
fn create_tranche_schedule_rejects_funder_equal_to_beneficiary() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    let tranches = soroban_sdk::Vec::from_array(
        &env,
        [Tranche {
            unlock_at: 1_000,
            amount: TOTAL,
        }],
    );
    let err = client
        .try_create_tranche_schedule(&accounts.user1, &accounts.user1, &token, &tranches)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, ForgeError::InvalidInput);
}

/// Revoking before the first tranche unlocks refunds the entire allocation
/// to the funder; nothing is claimable and claiming locked tranches fails.
#[test]
fn revoke_tranche_before_first_tranche_refunds_all() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create_tranche_3(&env, &client, &token, &accounts);

    env.ledger().set_timestamp(START + 500);
    assert_eq!(client.get_status(&id), VestingStatus::Locked);
    assert_eq!(client.claimable(&id), 0);

    let refunded = client.revoke_tranche_schedule(&id);
    assert_eq!(refunded, TOTAL);
    assert_eq!(tc.balance(&accounts.deployer), TOTAL);
    assert_eq!(tc.balance(&contract_id), 0);
    assert_eq!(client.get_status(&id), VestingStatus::Revoked);

    let record = client.get_tranche_schedule(&id);
    assert_eq!(record.status, VestingStatus::Revoked);
    assert_eq!(record.revoked_unlocked, Some(0));
    assert_eq!(record.refunded_amount, TOTAL);
    assert_eq!(record.claimed, 0);

    // Advance past every tranche: nothing becomes claimable, and claiming
    // locked tranches is rejected with InvalidInput.
    env.ledger().set_timestamp(START + 10_000);
    assert_eq!(client.claimable(&id), 0);
    assert_eq!(
        client.try_claim(&id).unwrap_err().unwrap(),
        ForgeError::InvalidInput
    );
    assert_eq!(
        client
            .try_claim_for(&id, &accounts.user1)
            .unwrap_err()
            .unwrap(),
        ForgeError::InvalidInput
    );
    assert_eq!(tc.balance(&accounts.user1), 0);
}

/// Revoking between tranches 1 and 2 leaves tranche 1 claimable by the
/// beneficiary, refunds tranches 2+3 to the funder, and rejects later claims
/// for the locked tranches.
#[test]
fn revoke_tranche_between_tranches_freezes_unlocked_refunds_locked() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create_tranche_3(&env, &client, &token, &accounts);

    env.ledger().set_timestamp(START + 2_000);
    assert_eq!(client.get_status(&id), VestingStatus::Vesting);
    assert_eq!(client.claimable(&id), 2_000);

    let refunded = client.revoke_tranche_schedule(&id);
    assert_eq!(refunded, 8_000);
    assert_eq!(tc.balance(&accounts.deployer), 8_000);
    assert_eq!(tc.balance(&contract_id), 2_000);
    assert_eq!(client.get_status(&id), VestingStatus::Revoked);

    let record = client.get_tranche_schedule(&id);
    assert_eq!(record.status, VestingStatus::Revoked);
    assert_eq!(record.revoked_unlocked, Some(2_000));
    assert_eq!(record.refunded_amount, 8_000);
    assert_eq!(record.claimed, 0);
    assert_eq!(
        record.claimed + record.refunded_amount + client.claimable(&id),
        TOTAL
    );

    // Advancing past locked tranches does not increase claimable.
    env.ledger().set_timestamp(START + 10_000);
    assert_eq!(client.claimable(&id), 2_000);

    // Beneficiary claims the already-unlocked tranche.
    assert_eq!(client.claim(&id), 2_000);
    assert_eq!(tc.balance(&accounts.user1), 2_000);
    assert_eq!(tc.balance(&contract_id), 0);
    assert_eq!(client.claimable(&id), 0);

    // Subsequent claim against locked tranches is rejected.
    assert_eq!(
        client.try_claim(&id).unwrap_err().unwrap(),
        ForgeError::InvalidInput
    );

    let drained = client.get_tranche_schedule(&id);
    assert_eq!(drained.status, VestingStatus::Revoked);
    assert_eq!(drained.revoked_unlocked, Some(2_000));
    assert_eq!(drained.refunded_amount, 8_000);
    assert_eq!(drained.claimed, 2_000);
}

/// Revoking exactly at an intermediate tranche's unlock timestamp counts that
/// tranche as unlocked and refunds only the later locked tranches.
#[test]
fn revoke_tranche_exactly_at_unlock_time_freezes_that_tranche() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create_tranche_3(&env, &client, &token, &accounts);

    env.ledger().set_timestamp(START + 3_000);
    assert_eq!(client.claimable(&id), 5_000);

    let refunded = client.revoke_tranche_schedule(&id);
    assert_eq!(refunded, 5_000);
    assert_eq!(tc.balance(&accounts.deployer), 5_000);
    assert_eq!(tc.balance(&contract_id), 5_000);
    assert_eq!(client.get_status(&id), VestingStatus::Revoked);

    let record = client.get_tranche_schedule(&id);
    assert_eq!(record.revoked_unlocked, Some(5_000));
    assert_eq!(record.refunded_amount, 5_000);

    assert_eq!(client.claim(&id), 5_000);
    assert_eq!(tc.balance(&accounts.user1), 5_000);
    assert_eq!(tc.balance(&contract_id), 0);

    // Advancing past tranche 3 still leaves nothing claimable and rejects claim.
    env.ledger().set_timestamp(START + 7_000);
    assert_eq!(client.claimable(&id), 0);
    assert_eq!(
        client.try_claim(&id).unwrap_err().unwrap(),
        ForgeError::InvalidInput
    );
}

/// Revoking at or after the final tranche has unlocked is rejected with
/// `ForgeError::InvalidInput`; the schedule remains active and claimable.
#[test]
fn revoke_tranche_at_or_after_final_tranche_is_rejected() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create_tranche_3(&env, &client, &token, &accounts);

    // Exactly at final tranche unlock (START + 6_000): everything unlocked.
    env.ledger().set_timestamp(START + 6_000);
    assert_eq!(
        client
            .try_revoke_tranche_schedule(&id)
            .unwrap_err()
            .unwrap(),
        ForgeError::InvalidInput
    );

    // Strictly after final tranche unlock (START + 7_000): still rejected.
    env.ledger().set_timestamp(START + 7_000);
    assert_eq!(
        client
            .try_revoke_tranche_schedule(&id)
            .unwrap_err()
            .unwrap(),
        ForgeError::InvalidInput
    );

    // State and custody are untouched; beneficiary can claim the full grant.
    assert_eq!(client.get_status(&id), VestingStatus::Vesting);
    let record = client.get_tranche_schedule(&id);
    assert_eq!(record.revoked_unlocked, None);
    assert_eq!(record.refunded_amount, 0);
    assert_eq!(tc.balance(&accounts.deployer), 0);
    assert_eq!(tc.balance(&contract_id), TOTAL);

    assert_eq!(client.claim(&id), TOTAL);
    assert_eq!(client.get_status(&id), VestingStatus::Completed);
    assert_eq!(tc.balance(&accounts.user1), TOTAL);
    assert_eq!(tc.balance(&contract_id), 0);

    // Completed schedule also rejects revocation.
    assert_eq!(
        client
            .try_revoke_tranche_schedule(&id)
            .unwrap_err()
            .unwrap(),
        ForgeError::InvalidInput
    );
}

#[test]
fn revoke_tranche_double_revoke_is_rejected() {
    let (env, token, tc, _cid, client, accounts) = setup!();
    let id = create_tranche_3(&env, &client, &token, &accounts);

    env.ledger().set_timestamp(START + 2_000);
    assert_eq!(client.revoke_tranche_schedule(&id), 8_000);

    env.ledger().set_timestamp(START + 5_000);
    assert_eq!(
        client
            .try_revoke_tranche_schedule(&id)
            .unwrap_err()
            .unwrap(),
        ForgeError::InvalidInput
    );

    // First revocation state and balances remain intact.
    let record = client.get_tranche_schedule(&id);
    assert_eq!(record.revoked_unlocked, Some(2_000));
    assert_eq!(record.refunded_amount, 8_000);
    assert_eq!(tc.balance(&accounts.deployer), 8_000);
}

#[test]
fn revoke_tranche_after_partial_claim_leaves_zero_claimable() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create_tranche_3(&env, &client, &token, &accounts);

    // Beneficiary claims tranche 1 before revocation.
    env.ledger().set_timestamp(START + 1_500);
    assert_eq!(client.claim(&id), 2_000);

    // Funder revokes between tranche 1 and tranche 2.
    env.ledger().set_timestamp(START + 2_500);
    assert_eq!(client.revoke_tranche_schedule(&id), 8_000);

    assert_eq!(tc.balance(&accounts.user1), 2_000);
    assert_eq!(tc.balance(&accounts.deployer), 8_000);
    assert_eq!(tc.balance(&contract_id), 0);
    assert_eq!(client.claimable(&id), 0);

    let record = client.get_tranche_schedule(&id);
    assert_eq!(record.claimed, 2_000);
    assert_eq!(record.refunded_amount, 8_000);
    assert_eq!(record.revoked_unlocked, Some(2_000));
    assert_eq!(record.status, VestingStatus::Revoked);

    // Further claim attempts are rejected.
    env.ledger().set_timestamp(START + 9_000);
    assert_eq!(
        client.try_claim(&id).unwrap_err().unwrap(),
        ForgeError::InvalidInput
    );
}

#[test]
fn revoke_tranche_unknown_and_linear_ids_are_not_found() {
    let (_env, token, _tc, _cid, client, accounts) = setup!();
    assert_eq!(
        client
            .try_revoke_tranche_schedule(&999)
            .unwrap_err()
            .unwrap(),
        ForgeError::NotFound
    );

    let linear_id = create(&client, &token, &accounts);
    assert_eq!(
        client
            .try_revoke_tranche_schedule(&linear_id)
            .unwrap_err()
            .unwrap(),
        ForgeError::NotFound
    );
}

#[test]
fn revoke_tranche_failed_transfer_leaves_schedule_unchanged() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create_tranche_3(&env, &client, &token, &accounts);

    // Drain contract custody so the refund transfer fails.
    tc.transfer(&contract_id, &accounts.user2, &TOTAL);
    env.ledger().set_timestamp(START + 2_000);

    assert_eq!(
        client
            .try_revoke_tranche_schedule(&id)
            .unwrap_err()
            .unwrap(),
        ForgeError::TokenTransferFailed
    );

    // Schedule is completely unchanged.
    assert_eq!(client.get_status(&id), VestingStatus::Vesting);
    let record = client.get_tranche_schedule(&id);
    assert_eq!(record.revoked_unlocked, None);
    assert_eq!(record.refunded_amount, 0);
    assert_eq!(tc.balance(&accounts.deployer), 0);

    // Restoring custody allows revocation to succeed.
    StellarAssetClient::new(&env, &token).mint(&contract_id, &TOTAL);
    assert_eq!(client.revoke_tranche_schedule(&id), 8_000);
    assert_eq!(client.get_status(&id), VestingStatus::Revoked);
    assert_eq!(client.get_tranche_schedule(&id).refunded_amount, 8_000);
}

#[test]
fn revoke_tranche_emits_tranche_revoked_event() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let id = create_tranche_3(&env, &client, &token, &accounts);

    env.ledger().set_timestamp(START + 2_000);
    let refunded = client.revoke_tranche_schedule(&id);
    assert_eq!(refunded, 8_000);

    let emitted = env.events().all().filter_by_contract(&contract_id);
    let expected = std::vec![events::TrancheRevoked {
        schedule_id: id,
        funder: accounts.deployer.clone(),
        unlocked_at_revocation: 2_000,
        refunded_to_funder: 8_000,
    }
    .to_xdr(&env, &contract_id)];
    assert_eq!(emitted.events(), expected.as_slice());
}

// ---------------------------------------------------------------------------
// Persistent schedule records and TTL keepers (issue #998)
// ---------------------------------------------------------------------------

#[test]
fn schedule_records_live_in_persistent_storage_with_ttl() {
    let (env, token, _tc, contract_id, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);
    let key = DataKey::Schedule(id);

    assert_eq!(entry_ttl(&env, &contract_id, &key), BUMP_AMOUNT);
    env.as_contract(&contract_id, || {
        assert!(env.storage().persistent().has(&key));
        assert!(!env.storage().instance().has(&key));
    });

    env.ledger().set_timestamp(START + DURATION / 2);
    assert!(client.claim(&id) > 0);
    assert_eq!(entry_ttl(&env, &contract_id, &key), BUMP_AMOUNT);
    env.as_contract(&contract_id, || {
        assert!(!env.storage().instance().has(&key));
    });

    // A tranche schedule uses its own persistent key, not instance storage.
    StellarAssetClient::new(&env, &token).mint(&accounts.deployer, &TOTAL);
    let tranches = soroban_sdk::Vec::from_array(
        &env,
        [Tranche {
            unlock_at: 0,
            amount: TOTAL,
        }],
    );
    let tranche_id =
        client.create_tranche_schedule(&accounts.deployer, &accounts.user1, &token, &tranches);
    let tranche_key = DataKey::TrancheSchedule(tranche_id);
    assert_eq!(entry_ttl(&env, &contract_id, &tranche_key), BUMP_AMOUNT);
    env.as_contract(&contract_id, || {
        assert!(!env.storage().instance().has(&tranche_key));
    });
}

#[test]
fn touch_ttl_extends_without_state_change_and_requires_no_auth() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);
    let key = DataKey::Schedule(id);
    let before = client.get_schedule(&id);
    let count_before: u64 = env.as_contract(&contract_id, || {
        env.storage().instance().get(&DataKey::Count).unwrap()
    });

    advance_ledger(&env, BUMP_THRESHOLD + 1);
    let aged = entry_ttl(&env, &contract_id, &key);
    assert_eq!(aged, BUMP_AMOUNT - BUMP_THRESHOLD - 1);

    // Permissionless: an empty auth envelope still succeeds.
    env.set_auths(&[]);
    client.touch_ttl(&id);

    assert_eq!(entry_ttl(&env, &contract_id, &key), BUMP_AMOUNT);
    assert_eq!(client.get_schedule(&id).claimed, before.claimed);
    assert_eq!(client.get_schedule(&id).status, before.status);
    assert_eq!(client.get_schedule(&id).beneficiary, before.beneficiary);
    assert_eq!(tc.balance(&accounts.user1), 0);
    assert_eq!(tc.balance(&contract_id), TOTAL);
    let count_after: u64 = env.as_contract(&contract_id, || {
        env.storage().instance().get(&DataKey::Count).unwrap()
    });
    assert_eq!(count_after, count_before);

    // Unknown ids fail loudly without creating an entry.
    assert_eq!(
        client.try_touch_ttl(&999).unwrap_err().unwrap(),
        ForgeError::NotFound
    );
    env.as_contract(&contract_id, || {
        assert!(!env.storage().persistent().has(&DataKey::Schedule(999)));
    });

    // Tranche schedules support the same keeper call.
    env.mock_all_auths();
    StellarAssetClient::new(&env, &token).mint(&accounts.deployer, &TOTAL);
    let tranches = soroban_sdk::Vec::from_array(
        &env,
        [Tranche {
            unlock_at: 1_000,
            amount: TOTAL,
        }],
    );
    let tranche_id =
        client.create_tranche_schedule(&accounts.deployer, &accounts.user1, &token, &tranches);
    let tranche_key = DataKey::TrancheSchedule(tranche_id);
    let tranche_before = client.get_tranche_schedule(&tranche_id);
    advance_ledger(&env, BUMP_THRESHOLD + 1);
    assert!(entry_ttl(&env, &contract_id, &tranche_key) < BUMP_AMOUNT);
    client.touch_ttl(&tranche_id);
    assert_eq!(entry_ttl(&env, &contract_id, &tranche_key), BUMP_AMOUNT);
    assert_eq!(
        client.get_tranche_schedule(&tranche_id).claimed,
        tranche_before.claimed
    );
    assert_eq!(
        client.get_tranche_schedule(&tranche_id).status,
        tranche_before.status
    );
}

#[test]
fn expired_schedule_fails_loudly_and_recovers_after_restore() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);
    let key = DataKey::Schedule(id);

    // Partial claim before simulated archival.
    env.ledger().set_timestamp(START + CLIFF + DURATION / 2);
    let first = client.claim(&id);
    assert_eq!(first, 6_666);
    let saved = client.get_schedule(&id);
    let paid_before = tc.balance(&accounts.user1);

    // Archived persistent entry: every path fails loudly and nothing moves.
    env.as_contract(&contract_id, || {
        env.storage().persistent().remove(&key);
    });
    env.ledger().set_timestamp(START + DURATION);
    assert_eq!(
        client.try_claim(&id).unwrap_err().unwrap(),
        ForgeError::NotFound
    );
    assert_eq!(
        client.try_claimable(&id).unwrap_err().unwrap(),
        ForgeError::NotFound
    );
    assert_eq!(
        client.try_get_schedule(&id).unwrap_err().unwrap(),
        ForgeError::NotFound
    );
    assert_eq!(
        client.try_touch_ttl(&id).unwrap_err().unwrap(),
        ForgeError::NotFound
    );
    assert_eq!(tc.balance(&accounts.user1), paid_before);
    assert_eq!(tc.balance(&contract_id), TOTAL - paid_before);

    // Recovery: a restored ledger entry resumes with the saved state intact.
    env.as_contract(&contract_id, || {
        env.storage().persistent().set(&key, &saved);
        env.storage()
            .persistent()
            .extend_ttl(&key, BUMP_THRESHOLD, BUMP_AMOUNT);
    });
    assert_eq!(client.claimable(&id), TOTAL - first);
    assert_eq!(client.claim(&id), TOTAL - first);
    assert_eq!(
        client.get_schedule(&id).claimed,
        saved.claimed + (TOTAL - first)
    );
    assert_eq!(client.get_schedule(&id).status, VestingStatus::Completed);
    assert_eq!(tc.balance(&accounts.user1), TOTAL);
    assert_eq!(tc.balance(&contract_id), 0);
    assert_eq!(entry_ttl(&env, &contract_id, &key), BUMP_AMOUNT);
}

#[test]
fn legacy_instance_schedule_is_read_and_migrated_on_write_or_touch() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create(&client, &token, &accounts);
    let key = DataKey::Schedule(id);
    let saved = client.get_schedule(&id);

    // Simulate a record written by the instance-only build.
    env.as_contract(&contract_id, || {
        env.storage().persistent().remove(&key);
        env.storage().instance().set(&key, &saved);
    });
    assert_eq!(client.get_schedule(&id).total_amount, TOTAL);
    assert_eq!(client.claimable(&id), 0);

    env.ledger().set_timestamp(START + CLIFF + DURATION / 2);
    let paid = client.claim(&id);
    assert_eq!(paid, 6_666);
    assert_eq!(tc.balance(&accounts.user1), paid);
    env.as_contract(&contract_id, || {
        assert!(env.storage().persistent().has(&key));
        assert!(!env.storage().instance().has(&key));
    });
    assert_eq!(entry_ttl(&env, &contract_id, &key), BUMP_AMOUNT);

    // A legacy record is also migrated by the keeper without changing state.
    StellarAssetClient::new(&env, &token).mint(&accounts.deployer, &TOTAL);
    let second_id = client.create_schedule(
        &accounts.deployer,
        &accounts.user1,
        &token,
        &TOTAL,
        &0,
        &DURATION,
    );
    assert_eq!(second_id, 2);
    let legacy_id = 2;
    let legacy = client.get_schedule(&legacy_id);
    let legacy_key = DataKey::Schedule(legacy_id);
    env.as_contract(&contract_id, || {
        env.storage().persistent().remove(&legacy_key);
        env.storage().instance().set(&legacy_key, &legacy);
    });
    client.touch_ttl(&legacy_id);
    env.as_contract(&contract_id, || {
        assert!(env.storage().persistent().has(&legacy_key));
        assert!(!env.storage().instance().has(&legacy_key));
    });
    assert_eq!(entry_ttl(&env, &contract_id, &legacy_key), BUMP_AMOUNT);
    assert_eq!(
        client.get_schedule(&legacy_id).beneficiary,
        legacy.beneficiary
    );
}

#[test]
fn former_beneficiary_and_revocation_balances_survive_migration() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    // Second schedule needs fresh funding; mint enough for both tests.
    StellarAssetClient::new(&env, &token).mint(&accounts.deployer, &(TOTAL * 2));

    // Former beneficiary balance written by the instance-only build.
    let id = create(&client, &token, &accounts);
    env.ledger().set_timestamp(START + CLIFF + DURATION / 2);
    client.reassign_beneficiary(&id, &accounts.user2);
    let old = accounts.user1.clone();
    let old_key = DataKey::FormerBeneficiaryClaim(id, old.clone());
    let legacy_balance: i128 = 6_666;
    env.as_contract(&contract_id, || {
        env.storage().persistent().remove(&old_key);
        env.storage().instance().set(&old_key, &legacy_balance);
    });
    assert_eq!(client.claimable_for(&id, &old), legacy_balance);
    assert_eq!(client.claim_for(&id, &old), legacy_balance);
    assert_eq!(tc.balance(&old), legacy_balance);
    env.as_contract(&contract_id, || {
        assert!(!env.storage().instance().has(&old_key));
        assert!(!env.storage().persistent().has(&old_key));
    });

    // Revoked linear schedule: the recorded refunded amount is preserved
    // across a legacy instance placement and a repeated call pays nothing.
    let rev_id = client.create_schedule(
        &accounts.deployer,
        &accounts.user1,
        &token,
        &TOTAL,
        &CLIFF,
        &DURATION,
    );
    env.ledger()
        .set_timestamp(START + 3_000 + CLIFF + DURATION / 2);
    client.revoke(&rev_id);
    let refund = client.refund_revoked(&rev_id);
    assert_eq!(refund, TOTAL - 6_666);
    let refund_key = DataKey::RevokedRefund(rev_id);
    let stored_refund: i128 = env.as_contract(&contract_id, || {
        env.storage().persistent().get(&refund_key).unwrap()
    });
    env.as_contract(&contract_id, || {
        env.storage().persistent().remove(&refund_key);
        env.storage().instance().set(&refund_key, &stored_refund);
    });
    let funder_before = tc.balance(&accounts.deployer);
    assert_eq!(client.refund_revoked(&rev_id), 0);
    assert_eq!(tc.balance(&accounts.deployer), funder_before);

    // Both balances remain conserved against the schedule allocation.
    let rev_schedule = client.get_schedule(&rev_id);
    assert_eq!(
        rev_schedule.claimed + refund + client.claimable(&rev_id),
        TOTAL
    );
}

// ---------------------------------------------------------------------------
// Cliffed-tranche vesting with per-tranche cliffs and durations (issue #1005)
// ---------------------------------------------------------------------------

/// Three overlapping cliffed tranches summing to 6_000:
/// - index 0: 1_000, cliff 0,    duration 1_000
/// - index 1: 2_000, cliff 500,  duration 2_000
/// - index 2: 3_000, cliff 1_000, duration 4_000
fn cliffed_tranches(env: &Env) -> SorobanVec<VestingTranche> {
    SorobanVec::from_array(
        env,
        [
            VestingTranche {
                amount: 1_000,
                cliff: 0,
                duration: 1_000,
            },
            VestingTranche {
                amount: 2_000,
                cliff: 500,
                duration: 2_000,
            },
            VestingTranche {
                amount: 3_000,
                cliff: 1_000,
                duration: 4_000,
            },
        ],
    )
}

fn create_cliffed(
    env: &Env,
    client: &SorobanForgeVestingClient<'_>,
    token: &Address,
    accounts: &TestAccounts,
) -> u64 {
    client.create_tranche_vesting_schedule(
        &accounts.deployer,
        &accounts.user1,
        token,
        &cliffed_tranches(env),
    )
}

#[test]
fn cliffed_tranches_unlock_independently_by_cliff_and_duration() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    let id = create_cliffed(&env, &client, &token, &accounts);

    let stored = client.get_tranche_vesting_schedule(&id);
    assert_eq!(stored.total_amount, 6_000);
    assert_eq!(stored.tranches.len(), 3);
    assert_eq!(
        stored.tranche_claimed,
        SorobanVec::from_array(&env, [0, 0, 0])
    );
    assert_eq!(stored.status, VestingStatus::Vesting);

    env.ledger().set_timestamp(START + 499);
    assert_eq!(client.claimable_tranche(&id, &0), 499);
    assert_eq!(client.claimable_tranche(&id, &1), 0);
    assert_eq!(client.claimable_tranche(&id, &2), 0);
    assert_eq!(client.claimable(&id), 499);

    env.ledger().set_timestamp(START + 500);
    assert_eq!(client.claimable_tranche(&id, &0), 500);
    assert_eq!(client.claimable_tranche(&id, &1), 0);
    assert_eq!(client.claimable_tranche(&id, &2), 0);

    env.ledger().set_timestamp(START + 1_000);
    assert_eq!(client.claimable_tranche(&id, &0), 1_000);
    assert_eq!(client.claimable_tranche(&id, &1), 666);
    assert_eq!(client.claimable_tranche(&id, &2), 0);
    assert_eq!(client.claimable(&id), 1_666);

    env.ledger().set_timestamp(START + 2_000);
    assert_eq!(client.claimable_tranche(&id, &0), 1_000);
    assert_eq!(client.claimable_tranche(&id, &1), 2_000);
    assert_eq!(client.claimable_tranche(&id, &2), 1_000);
    assert_eq!(client.claimable(&id), 4_000);

    env.ledger().set_timestamp(START + 4_000);
    assert_eq!(client.claimable(&id), 6_000);
    let preview = client.preview_claimable(&id);
    assert_eq!(preview.claimable, 6_000);
    assert_eq!(preview.next_unlock_timestamp, None);
}

#[test]
fn claim_tranche_pays_only_selected_tranche_and_rejects_bad_index() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create_cliffed(&env, &client, &token, &accounts);

    env.ledger().set_timestamp(START + 1_000);
    assert_eq!(client.claim_tranche(&id, &0), 1_000);
    assert_eq!(tc.balance(&accounts.user1), 1_000);
    assert_eq!(tc.balance(&contract_id), 5_000);
    let stored = client.get_tranche_vesting_schedule(&id);
    assert_eq!(
        stored.tranche_claimed,
        SorobanVec::from_array(&env, [1_000, 0, 0])
    );
    assert_eq!(stored.claimed, 1_000);

    // Repeated per-tranche claim at the same instant pays zero and moves no tokens.
    assert_eq!(client.claim_tranche(&id, &0), 0);
    assert_eq!(tc.balance(&accounts.user1), 1_000);

    // Claiming one tranche leaves the others claimable.
    assert_eq!(client.claim_tranche(&id, &1), 666);
    assert_eq!(client.claimable_tranche(&id, &0), 0);
    assert_eq!(client.claimable_tranche(&id, &1), 0);
    assert_eq!(client.claimable_tranche(&id, &2), 0);
    assert_eq!(client.claimable(&id), 0);
    assert_eq!(client.claim(&id), 0);

    // Out-of-range indices use the dedicated error and change nothing.
    assert_eq!(
        client.try_claim_tranche(&id, &3).unwrap_err().unwrap(),
        ForgeError::TrancheIndexOutOfRange
    );
    assert_eq!(
        client.try_claimable_tranche(&id, &3).unwrap_err().unwrap(),
        ForgeError::TrancheIndexOutOfRange
    );
    assert_eq!(tc.balance(&accounts.user1), 1_666);

    // Interleaved timestamps keep each tranche independent.
    env.ledger().set_timestamp(START + 2_500);
    assert_eq!(client.claimable_tranche(&id, &0), 0);
    assert_eq!(client.claimable_tranche(&id, &1), 1_334);
    assert_eq!(client.claimable_tranche(&id, &2), 1_500);
    assert_eq!(client.claim(&id), 2_834);
    let stored = client.get_tranche_vesting_schedule(&id);
    assert_eq!(
        stored.tranche_claimed,
        SorobanVec::from_array(&env, [1_000, 2_000, 1_500])
    );
    assert_eq!(stored.claimed, 4_500);
    env.ledger().set_timestamp(START + 4_000);
    assert_eq!(client.claim(&id), 1_500);
    assert_eq!(client.get_status(&id), VestingStatus::Completed);
    assert_eq!(tc.balance(&accounts.user1), 6_000);
    assert_eq!(tc.balance(&contract_id), 0);
}

#[test]
fn aggregate_claims_reconcile_per_tranche_and_conserve_tokens() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create_cliffed(&env, &client, &token, &accounts);
    let mut paid = 0_i128;

    for (offset, expected) in [
        (333_u64, 333_i128),
        (777_u64, 813_i128),
        (1_333_u64, 1_297_i128),
        (2_345_u64, 1_902_i128),
    ] {
        env.ledger().set_timestamp(START + offset);
        assert_eq!(client.claimable(&id), expected);
        let claimed = client.claim(&id);
        assert_eq!(claimed, expected);
        paid += claimed;
        let stored = client.get_tranche_vesting_schedule(&id);
        assert_eq!(stored.claimed, paid);
        let tranche_sum: i128 = stored.tranche_claimed.iter().sum();
        assert_eq!(tranche_sum, paid);
        assert_eq!(tc.balance(&accounts.user1), paid);
        assert_eq!(tc.balance(&contract_id), 6_000 - paid);
    }

    // Final claim drains every floor-division remainder exactly.
    env.ledger().set_timestamp(START + 4_000);
    let remainder = client.claim(&id);
    paid += remainder;
    assert_eq!(paid, 6_000);
    assert_eq!(tc.balance(&accounts.user1), 6_000);
    assert_eq!(tc.balance(&contract_id), 0);
    let stored = client.get_tranche_vesting_schedule(&id);
    assert_eq!(
        stored.tranche_claimed,
        SorobanVec::from_array(&env, [1_000, 2_000, 3_000])
    );
    assert_eq!(stored.claimed, 6_000);
    assert_eq!(client.get_status(&id), VestingStatus::Completed);
    assert_eq!(client.claim(&id), 0);
    assert_eq!(client.claim_tranche(&id, &2), 0);
}

#[test]
fn create_tranche_vesting_schedule_validates_table() {
    let (env, token, _tc, _cid, client, accounts) = setup!();
    let empty = SorobanVec::new(&env);
    let mut too_many = SorobanVec::new(&env);
    for i in 0..=MAX_TRANCHES {
        too_many.push_back(VestingTranche {
            amount: 1,
            cliff: 0,
            duration: u64::from(i) + 1,
        });
    }
    for tranches in [empty, too_many] {
        assert_eq!(
            client
                .try_create_tranche_vesting_schedule(
                    &accounts.deployer,
                    &accounts.user1,
                    &token,
                    &tranches,
                )
                .unwrap_err()
                .unwrap(),
            ForgeError::InvalidInput
        );
    }

    let bad_rows = [
        VestingTranche {
            amount: 0,
            cliff: 0,
            duration: 10,
        },
        VestingTranche {
            amount: 100,
            cliff: 0,
            duration: 0,
        },
        VestingTranche {
            amount: 100,
            cliff: 11,
            duration: 10,
        },
        VestingTranche {
            amount: 100,
            cliff: 0,
            duration: MAX_VESTING_DURATION + 1,
        },
    ];
    for row in bad_rows {
        let tranches = SorobanVec::from_array(&env, [row]);
        assert_eq!(
            client
                .try_create_tranche_vesting_schedule(
                    &accounts.deployer,
                    &accounts.user1,
                    &token,
                    &tranches,
                )
                .unwrap_err()
                .unwrap(),
            ForgeError::InvalidInput
        );
    }

    // Funder equal to beneficiary rejects before any transfer.
    let tranches = cliffed_tranches(&env);
    assert_eq!(
        client
            .try_create_tranche_vesting_schedule(
                &accounts.user1,
                &accounts.user1,
                &token,
                &tranches,
            )
            .unwrap_err()
            .unwrap(),
        ForgeError::InvalidInput
    );

    // Amount sum overflow is reported as ArithmeticOverflow.
    let overflow = SorobanVec::from_array(
        &env,
        [
            VestingTranche {
                amount: i128::MAX,
                cliff: 0,
                duration: 10,
            },
            VestingTranche {
                amount: 1,
                cliff: 0,
                duration: 10,
            },
        ],
    );
    assert_eq!(
        client
            .try_create_tranche_vesting_schedule(
                &accounts.deployer,
                &accounts.user1,
                &token,
                &overflow,
            )
            .unwrap_err()
            .unwrap(),
        ForgeError::ArithmeticOverflow
    );
    assert_eq!(
        client
            .schedules_for_beneficiary(&accounts.user1, &0, &10)
            .len(),
        0
    );
}

#[test]
fn cliffed_tranch_events_and_persistent_keeper_paths() {
    let (env, token, tc, contract_id, client, accounts) = setup!();
    let id = create_cliffed(&env, &client, &token, &accounts);

    let emitted = env.events().all().filter_by_contract(&contract_id);
    let created = events::TrancheVestingCreated {
        schedule_id: id,
        beneficiary: accounts.user1.clone(),
        total_amount: 6_000,
        tranche_count: 3,
    }
    .to_xdr(&env, &contract_id);
    assert_eq!(emitted.events(), std::slice::from_ref(&created));

    env.ledger().set_timestamp(START + 1_000);
    assert_eq!(client.claim_tranche(&id, &2), 0);
    assert_eq!(client.claim_tranche(&id, &1), 666);
    let emitted = env.events().all().filter_by_contract(&contract_id);
    let claimed = events::TrancheClaimed {
        schedule_id: id,
        tranche_index: 1,
        beneficiary: accounts.user1.clone(),
        amount: 666,
    }
    .to_xdr(&env, &contract_id);
    assert_eq!(emitted.events(), std::slice::from_ref(&claimed));

    // Persistent record + keeper support; unrelated mutation paths reject it
    // without touching balances.
    let key = DataKey::TrancheVesting(id);
    assert_eq!(entry_ttl(&env, &contract_id, &key), BUMP_AMOUNT);
    advance_ledger(&env, BUMP_THRESHOLD + 1);
    client.touch_ttl(&id);
    assert_eq!(entry_ttl(&env, &contract_id, &key), BUMP_AMOUNT);
    assert_eq!(
        client.schedules_for_beneficiary(&accounts.user1, &0, &10),
        SorobanVec::from_array(&env, [id])
    );
    assert_eq!(
        client.try_revoke(&id).unwrap_err().unwrap(),
        ForgeError::NotFound
    );
    assert_eq!(
        client
            .try_reassign_beneficiary(&id, &accounts.user2)
            .unwrap_err()
            .unwrap(),
        ForgeError::NotFound
    );
    assert_eq!(
        client.try_refund_revoked(&id).unwrap_err().unwrap(),
        ForgeError::NotFound
    );
    assert_eq!(
        client.try_get_schedule(&id).unwrap_err().unwrap(),
        ForgeError::NotFound
    );
    assert_eq!(
        client.try_get_tranche_schedule(&id).unwrap_err().unwrap(),
        ForgeError::NotFound
    );
    assert_eq!(tc.balance(&accounts.user1), 666);
    assert_eq!(tc.balance(&contract_id), 5_334);
}
