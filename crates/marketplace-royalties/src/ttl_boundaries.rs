//! TTL boundary tests for royalty configurations and pending rotations across
//! long gaps between sales.
//!
//! Every persistent entry is extended to `BUMP_AMOUNT` ledgers (30 days) when
//! it is written or bumped, and only when its remaining TTL has fallen to
//! `BUMP_THRESHOLD` or below (one day of age). These tests advance the ledger
//! past those horizons with and without activity in between.
//!
//! The Soroban test environment archives an entry whose TTL has run out and
//! restores it, at `min_persistent_entry_ttl`, the next time it is touched,
//! instead of making it disappear. The tests therefore assert the TTL
//! accounting that decides expiry: an entry is still readable on the last
//! ledger of its TTL, an extended entry resets to `BUMP_AMOUNT`, and an entry
//! that was not extended falls back to the minimum TTL once it crosses expiry.
//!
//! Covered:
//! 1. Without activity, every entry reaches TTL 0 exactly `BUMP_AMOUNT`
//!    ledgers after its write, is still readable there, and is not renewed
//!    by crossing it.
//! 2. With settlement activity (`settle_sale` and `settle_sales`) or keeper
//!    calls (`touch_ttl`) at intervals shorter than the horizon, the
//!    configuration, split, cap, tiers, and summary never run out.
//! 3. The bump threshold: `touch_ttl` leaves an entry alone one ledger before
//!    it falls to `BUMP_THRESHOLD` and extends it on that ledger.
//! 4. A pending rotation is valid for `BUMP_AMOUNT` ledgers from its proposal
//!    whatever other activity happens, can be accepted up to its last ledger,
//!    and is refreshed only by proposing again.

use crate::{DataKey, MarketplaceRoyalties, SorobanForgeMarketplaceRoyaltiesClient};
use soroban_forge_shared_utils::ttl::{BUMP_AMOUNT, BUMP_THRESHOLD, DAY_IN_LEDGERS};
use soroban_forge_test_utils::{advance_ledger, entry_ttl};
use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::token::{Client as TokenClient, StellarAssetClient};
use soroban_sdk::{Address, Env};

/// Interval between activity in the long-gap tests: 25 days, inside the
/// 30-day horizon but far past the one-day bump threshold.
const GAP: u32 = 25 * DAY_IN_LEDGERS;
const ROUNDS: u32 = 4;
const SALE: i128 = 1_000;

/// Remaining TTLs of every persistent entry a collection owns.
#[derive(Debug, PartialEq, Eq)]
struct Ttls {
    royalty: u32,
    splits: u32,
    cap: u32,
    tiers: u32,
    summary: u32,
    pending: u32,
}

impl Ttls {
    /// The five entries that settlement or the keeper are expected to keep alive.
    fn config(&self) -> [u32; 5] {
        [
            self.royalty,
            self.splits,
            self.cap,
            self.tiers,
            self.summary,
        ]
    }
}

struct World {
    env: Env,
    contract_id: Address,
    token: Address,
    collection: Address,
    recipient: Address,
    new_recipient: Address,
    payer: Address,
    seller: Address,
}

/// A collection with every kind of entry present at once: a split (written
/// by `set_royalty`), a max cap, tiers, a summary (from one settled sale),
/// and a pending rotation, all written in the same ledger.
fn setup() -> World {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let token = env.register_stellar_asset_contract_v2(admin).address();
    let collection = Address::generate(&env);
    let recipient = Address::generate(&env);
    let new_recipient = Address::generate(&env);
    let payer = Address::generate(&env);
    let seller = Address::generate(&env);
    StellarAssetClient::new(&env, &token).mint(&payer, &1_000_000_i128);

    let contract_id = env.register(MarketplaceRoyalties, (&Address::generate(&env),));
    let client = SorobanForgeMarketplaceRoyaltiesClient::new(&env, &contract_id);
    client.set_royalty(&collection, &recipient, &500_u32);
    client.set_max_royalty_cap(&collection, &600_u32);
    client.set_royalty_tiers(&collection, &soroban_sdk::vec![&env, (1_i128, 400_u32)]);
    client.settle_sale(&collection, &token, &payer, &seller, &SALE);
    client.propose_recipient_rotation(&collection, &recipient, &new_recipient);

    World {
        env,
        contract_id,
        token,
        collection,
        recipient,
        new_recipient,
        payer,
        seller,
    }
}

impl World {
    fn client(&self) -> SorobanForgeMarketplaceRoyaltiesClient<'_> {
        SorobanForgeMarketplaceRoyaltiesClient::new(&self.env, &self.contract_id)
    }

    fn ttls(&self) -> Ttls {
        let ttl = |key: DataKey| entry_ttl(&self.env, &self.contract_id, &key);
        Ttls {
            royalty: ttl(DataKey::Royalty(self.collection.clone())),
            splits: ttl(DataKey::Splits(self.collection.clone())),
            cap: ttl(DataKey::MaxCap(self.collection.clone())),
            tiers: ttl(DataKey::Tiers(self.collection.clone())),
            summary: ttl(DataKey::Summary(self.collection.clone())),
            pending: ttl(DataKey::PendingRotation(
                self.collection.clone(),
                self.recipient.clone(),
            )),
        }
    }

    /// The TTL of an entry that ran out and was restored: the network's
    /// minimum, counted inclusively from the ledger it was restored on.
    fn restored_ttl(&self) -> u32 {
        self.env.ledger().get().min_persistent_entry_ttl - 1
    }

    /// Settle one sale through `settle_sale`, or a one-sale batch through
    /// `settle_sales`, so both entrypoints are exercised.
    fn settle(&self, batch: bool) {
        let client = self.client();
        if batch {
            let sales = soroban_sdk::vec![&self.env, (self.seller.clone(), SALE)];
            client.settle_sales(&self.collection, &self.token, &self.payer, &sales);
        } else {
            client.settle_sale(
                &self.collection,
                &self.token,
                &self.payer,
                &self.seller,
                &SALE,
            );
        }
    }

    /// Everything a reader of the collection relies on is intact and readable.
    fn assert_readable(&self) {
        let client = self.client();
        assert_eq!(client.get_royalty(&self.collection).bps, 500);
        assert_eq!(client.get_royalty_splits(&self.collection).len(), 1);
        assert_eq!(client.get_max_royalty_cap(&self.collection), 600);
        assert_eq!(client.get_royalty_tiers(&self.collection).len(), 1);
        assert!(client.get_settlement_summary(&self.collection).sales >= 1);
    }
}

#[test]
fn every_entry_starts_at_the_full_horizon() {
    let w = setup();
    assert_eq!(
        w.ttls(),
        Ttls {
            royalty: BUMP_AMOUNT,
            splits: BUMP_AMOUNT,
            cap: BUMP_AMOUNT,
            tiers: BUMP_AMOUNT,
            summary: BUMP_AMOUNT,
            pending: BUMP_AMOUNT,
        }
    );
}

#[test]
fn without_activity_entries_stay_readable_through_their_last_ledger() {
    let w = setup();

    advance_ledger(&w.env, BUMP_AMOUNT - 1);
    assert_eq!(
        w.ttls(),
        Ttls {
            royalty: 1,
            splits: 1,
            cap: 1,
            tiers: 1,
            summary: 1,
            pending: 1,
        }
    );
    w.assert_readable();

    // The last ledger of the TTL: nothing is left, and nothing has been lost.
    advance_ledger(&w.env, 1);
    assert_eq!(
        w.ttls(),
        Ttls {
            royalty: 0,
            splits: 0,
            cap: 0,
            tiers: 0,
            summary: 0,
            pending: 0,
        }
    );
    w.assert_readable();
    assert_eq!(
        w.client().get_pending_rotation(&w.collection, &w.recipient),
        Some(w.new_recipient.clone())
    );
}

#[test]
fn without_activity_crossing_the_horizon_is_not_renewed() {
    let w = setup();

    advance_ledger(&w.env, BUMP_AMOUNT + 1);
    // Reading alone never extends a TTL: an entry past its horizon is only
    // back at the network minimum, and nowhere near a fresh 30 days.
    let min = w.restored_ttl();
    assert!(min < BUMP_THRESHOLD);
    assert_eq!(
        w.ttls(),
        Ttls {
            royalty: min,
            splits: min,
            cap: min,
            tiers: min,
            summary: min,
            pending: min,
        }
    );
    w.assert_readable();
}

#[test]
fn settlement_across_long_gaps_keeps_the_configuration_alive() {
    let w = setup();

    for round in 0..ROUNDS {
        advance_ledger(&w.env, GAP);
        // Each gap is shorter than the horizon, so nothing has run out yet.
        for ttl in w.ttls().config() {
            assert_eq!(ttl, BUMP_AMOUNT - GAP, "round {round}: before settlement");
        }

        w.settle(round % 2 == 1);

        // Settlement renews every entry the configuration depends on,
        // including the max cap.
        for ttl in w.ttls().config() {
            assert_eq!(ttl, BUMP_AMOUNT, "round {round}: after settlement");
        }
        w.assert_readable();
    }
    assert_eq!(
        w.client().get_settlement_summary(&w.collection).sales,
        1 + ROUNDS
    );
}

#[test]
fn keeper_across_long_gaps_keeps_the_configuration_alive() {
    let w = setup();

    for round in 0..ROUNDS {
        advance_ledger(&w.env, GAP);
        for ttl in w.ttls().config() {
            assert_eq!(ttl, BUMP_AMOUNT - GAP, "round {round}: before the keeper");
        }

        w.client().touch_ttl(&w.collection);

        for ttl in w.ttls().config() {
            assert_eq!(ttl, BUMP_AMOUNT, "round {round}: after the keeper");
        }
        w.assert_readable();
    }
}

#[test]
fn touch_ttl_extends_exactly_when_an_entry_reaches_the_bump_threshold() {
    let w = setup();
    let one_day = BUMP_AMOUNT - BUMP_THRESHOLD;

    // One ledger before the threshold the keeper leaves entries alone.
    advance_ledger(&w.env, one_day - 1);
    for ttl in w.ttls().config() {
        assert_eq!(ttl, BUMP_THRESHOLD + 1);
    }
    w.client().touch_ttl(&w.collection);
    for ttl in w.ttls().config() {
        assert_eq!(ttl, BUMP_THRESHOLD + 1);
    }

    // On the threshold ledger it extends them back to the full horizon.
    advance_ledger(&w.env, 1);
    for ttl in w.ttls().config() {
        assert_eq!(ttl, BUMP_THRESHOLD);
    }
    w.client().touch_ttl(&w.collection);
    for ttl in w.ttls().config() {
        assert_eq!(ttl, BUMP_AMOUNT);
    }
}

#[test]
fn pending_rotation_can_be_accepted_on_its_last_ledger_despite_activity() {
    let w = setup();

    // Settlement and keeper activity renew the configuration but never the
    // pending rotation, which keeps counting down from its proposal.
    advance_ledger(&w.env, GAP);
    w.settle(false);
    w.client().touch_ttl(&w.collection);
    assert_eq!(w.ttls().pending, BUMP_AMOUNT - GAP);

    advance_ledger(&w.env, BUMP_AMOUNT - GAP - 1);
    w.settle(true);
    assert_eq!(w.ttls().pending, 1);

    // The last ledger: still pending, and still acceptable.
    advance_ledger(&w.env, 1);
    assert_eq!(w.ttls().pending, 0);
    assert_eq!(
        w.client().get_pending_rotation(&w.collection, &w.recipient),
        Some(w.new_recipient.clone())
    );
    w.client()
        .accept_recipient_rotation(&w.collection, &w.recipient);

    // The accepted rotation redirects the royalty on the next sale.
    let token = TokenClient::new(&w.env, &w.token);
    let before = token.balance(&w.new_recipient);
    w.settle(false);
    assert!(token.balance(&w.new_recipient) > before);
    assert_eq!(
        w.client().get_pending_rotation(&w.collection, &w.recipient),
        None
    );
}

#[test]
fn pending_rotation_runs_out_on_its_own_while_the_configuration_stays_alive() {
    let w = setup();

    // Keep the configuration renewed past the pending rotation's horizon.
    for _ in 0..2 {
        advance_ledger(&w.env, GAP / 2 + BUMP_AMOUNT / 4);
        w.settle(false);
    }
    let ttls = w.ttls();
    for ttl in ttls.config() {
        assert_eq!(ttl, BUMP_AMOUNT);
    }
    // The pending rotation crossed its horizon without being renewed.
    assert_eq!(ttls.pending, w.restored_ttl());
    assert!(ttls.pending < BUMP_THRESHOLD);
}

#[test]
fn proposing_again_renews_a_pending_rotation() {
    let w = setup();

    // Within one day of the proposal the TTL is above the threshold, so a
    // repeat proposal changes nothing.
    advance_ledger(&w.env, DAY_IN_LEDGERS / 2);
    w.client()
        .propose_recipient_rotation(&w.collection, &w.recipient, &w.new_recipient);
    assert_eq!(w.ttls().pending, BUMP_AMOUNT - DAY_IN_LEDGERS / 2);

    // Later, proposing again extends it to the full horizon.
    advance_ledger(&w.env, GAP);
    assert_eq!(w.ttls().pending, BUMP_AMOUNT - GAP - DAY_IN_LEDGERS / 2);
    w.client()
        .propose_recipient_rotation(&w.collection, &w.recipient, &w.new_recipient);
    assert_eq!(w.ttls().pending, BUMP_AMOUNT);
}

#[test]
fn distribution_across_long_gaps_keeps_the_max_cap_alive() {
    let w = setup();

    for round in 0..ROUNDS {
        advance_ledger(&w.env, GAP);
        assert_eq!(w.ttls().cap, BUMP_AMOUNT - GAP, "round {round}: before");
        w.client()
            .distribute(&w.collection, &w.token, &w.payer, &w.seller, &SALE);
        for ttl in w.ttls().config() {
            assert_eq!(ttl, BUMP_AMOUNT, "round {round}: after distribution");
        }
    }
}

#[test]
fn settlement_token_allowlist_is_kept_alive_by_settlement_and_keeper() {
    let w = setup();
    let client = w.client();
    let tokens = soroban_sdk::vec![&w.env, w.token.clone()];
    client.set_settlement_tokens(&w.collection, &tokens);
    let key = DataKey::SettlementTokens(w.collection.clone());
    assert_eq!(entry_ttl(&w.env, &w.contract_id, &key), BUMP_AMOUNT);
    advance_ledger(&w.env, BUMP_AMOUNT - BUMP_THRESHOLD);
    w.settle(false);
    assert_eq!(entry_ttl(&w.env, &w.contract_id, &key), BUMP_AMOUNT);
    advance_ledger(&w.env, BUMP_AMOUNT - BUMP_THRESHOLD);
    w.settle(true);
    assert_eq!(entry_ttl(&w.env, &w.contract_id, &key), BUMP_AMOUNT);
    advance_ledger(&w.env, BUMP_AMOUNT - BUMP_THRESHOLD);
    client.touch_ttl(&w.collection);
    assert_eq!(entry_ttl(&w.env, &w.contract_id, &key), BUMP_AMOUNT);
    assert_eq!(client.get_settlement_tokens(&w.collection), tokens);
}
