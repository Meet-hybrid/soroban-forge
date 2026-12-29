import { Buffer } from "buffer";
import { Address } from "@stellar/stellar-sdk";
import {
  AssembledTransaction,
  Client as ContractClient,
  ClientOptions as ContractClientOptions,
  MethodOptions,
  Result,
  Spec as ContractSpec,
} from "@stellar/stellar-sdk/contract";
import type {
  u32,
  i32,
  u64,
  i64,
  u128,
  i128,
  u256,
  i256,
  Option,
  Timepoint,
  Duration,
} from "@stellar/stellar-sdk/contract";
export * from "@stellar/stellar-sdk";
export * as contract from "@stellar/stellar-sdk/contract";
export * as rpc from "@stellar/stellar-sdk/rpc";

if (typeof window !== "undefined") {
  //@ts-ignore Buffer exists
  window.Buffer = window.Buffer || Buffer;
}





/**
 * A royalty configuration for a single collection.
 */
export interface Royalty {
  /**
 * Royalty rate in basis points (100 bps = 1%).
 */
bps: u32;
  /**
 * Collection (NFT contract) this configuration applies to.
 */
collection: string;
  /**
 * Address entitled to royalty payments.
 */
recipient: string;
  /**
 * Whether the configuration is currently enforced.
 */
status: RoyaltyStatus;
}


/**
 * The split one sale of a collection would apply at settlement time, as
 * returned by [`MarketplaceRoyalties::quote_sale`]. For a split config,
 * `royalty_amount` sums the independently floored share for each recipient.
 *
 * Per-sale counterpart of [`SettlementSummary`]: where the summary
 * accumulates what *was* settled, a quote derives what one settlement
 * *would* move. `royalty_amount + seller_net == gross` exactly — the
 * floor-rounding remainder stays with the seller, as in every settled
 * sale.
 */
export interface SaleQuote {
  /**
 * The sale amount the quote was computed for.
 */
gross: i128;
  /**
 * Whether settlement is currently paused for this collection.
 */
is_paused: boolean;
  /**
 * Minimum accepted sale amount, or `0` when no minimum is configured.
 */
minimum_sale_amount: i128;
  /**
 * Royalty share: `gross * royalty_bps / 10_000`, floored — the exact
 * amount a settlement would transfer to the configured recipient.
 */
royalty_amount: i128;
  /**
 * Effective royalty rate applied, in basis points. Zero for a
 * `Disabled` configuration — matching `settle_sale`, which settles
 * such a sale in full to the seller.
 */
royalty_bps: u32;
  /**
 * Seller's net: `gross - royalty_amount` — the exact amount a
 * settlement would transfer to the seller.
 */
seller_net: i128;
}


/**
 * The quotes and totals for a batch of sales, as returned by
 * [`MarketplaceRoyalties::quote_sales`].
 *
 * Batch counterpart of [`SaleQuote`]: `quotes` holds one [`SaleQuote`] per
 * sale in request order, and the totals are exactly what a `settle_sales`
 * call with the same arguments would add to the collection's
 * [`SettlementSummary`] (`gross_total` to `gross_volume`, `royalty_total` to
 * `royalties_paid`). `royalty_total + seller_total == gross_total` exactly.
 */
export interface BatchQuote {
  /**
 * Sum of every sale amount in the batch.
 */
gross_total: i128;
  /**
 * Whether settlement is currently paused for this collection.
 */
is_paused: boolean;
  /**
 * One quote per sale, in the order the sales were supplied.
 */
quotes: Array<SaleQuote>;
  /**
 * Sum of every royalty share across all sales and recipients.
 */
royalty_total: i128;
  /**
 * Sum of every seller net: `gross_total - royalty_total`.
 */
seller_total: i128;
}


/**
 * The aggregate royalty amount and seller amount for one atomic settlement:
 * one `settle_sale` invocation, or one sale of a `settle_sales` batch.
 * `royalty_share` aggregates every recipient's separately floored payment.
 */
export interface Settlement {
  /**
 * Total amount transferred to all configured royalty recipients.
 */
royalty_share: i128;
  /**
 * Amount transferred to the seller.
 */
seller_net: i128;
}


/**
 * One recipient and its basis-point rate in a collection split.
 */
export interface RoyaltyShare {
  bps: u32;
  recipient: string;
}

/**
 * Lifecycle state of a registered royalty configuration.
 */
export type RoyaltyStatus = {tag: "Active", values: void} | {tag: "Disabled", values: void};


/**
 * One page of the collections that have royalties configured.
 */
export interface CollectionPage {
  /**
 * Collections in the order they were first configured.
 */
collections: Array<string>;
  /**
 * Cursor for the next page, or `None` when this is the last one.
 */
next_cursor: Option<u32>;
}


/**
 * A royalty increase that has been scheduled but not yet applied, as
 * returned by [`MarketplaceRoyalties::get_pending_royalty`].
 *
 * Until `effective_at` (ledger timestamp, seconds) every sale still settles
 * at the live rate; from `effective_at` on, the increase is the live rate.
 */
export interface PendingRoyalty {
  /**
 * Total rate in basis points that takes effect (sum of `recipients`).
 */
bps: u32;
  /**
 * Ledger timestamp from which the increase applies to sales.
 */
effective_at: u64;
  /**
 * Recipients and rates that take effect, in registration order.
 */
recipients: Array<RoyaltyShare>;
}


/**
 * Complete read-only configuration snapshot for one collection.
 */
export interface CollectionConfig {
  /**
 * Collection-wide maximum royalty rate in basis points.
 */
max_royalty_cap: u32;
  /**
 * Pending recipient rotations as `(current, proposed)` pairs for every
 * configured recipient with a rotation in flight.
 */
pending_rotations: Array<readonly [string, string]>;
  /**
 * The stored royalty configuration record.
 */
royalty: Royalty;
  /**
 * Every configured recipient and rate, in registration order.
 */
splits: Array<RoyaltyShare>;
  /**
 * Configured price-bracket tiers; empty when none are set.
 */
tiers: Array<readonly [i128, u32]>;
}


/**
 * Read-only breakdown of a sale using the currently registered split.
 */
export interface SettlementPreview {
  /**
 * Sale amount before royalties.
 */
gross: i128;
  /**
 * Whether settlement is currently paused for this collection.
 */
is_paused: boolean;
  /**
 * Recipients and their floored payments in registration order, including zero payments.
 */
recipients: Array<readonly [string, i128]>;
  /**
 * Aggregate-rate floored royalty minus the sum of individually floored payments.
 * This amount is already included in seller_net.
 */
rounding_residue: i128;
  /**
 * Sum of all recipient payments.
 */
royalty_amount: i128;
  /**
 * Gross amount minus royalty payments.
 */
seller_net: i128;
}


/**
 * Cumulative settlement totals for one collection.
 */
export interface SettlementSummary {
  /**
 * Sum of every settled sale amount.
 */
gross_volume: i128;
  /**
 * Sum of every royalty share transferred across all recipients.
 */
royalties_paid: i128;
  /**
 * Number of sales settled so far.
 */
sales: u32;
}


/**
 * Cumulative settlement totals for one collection and settlement token.
 */
export interface TokenSettlementSummary {
  /**
 * Sum of every settled sale amount in `token`.
 */
gross_volume: i128;
  /**
 * Sum of every royalty share transferred in `token`.
 */
royalties_paid: i128;
  /**
 * Number of sales settled so far in `token`.
 */
sales: u32;
  /**
 * Token whose settlements these totals describe.
 */
token: string;
}










/**
 * Shared error type used across all Soroban Forge contracts.
 *
 * Defining a single error enum in `shared-utils` keeps the on-chain error
 * space consistent and intelligible to SDK consumers, and avoids every
 * contract re-declaring the same failure modes. Contract crates may expose
 * their own domain-specific errors, but should prefer these where they fit.
 *
 * Error codes start at 1; code 0 is reserved by the Soroban host.
 */
export const ForgeError = {
  /**
   * The caller is not permitted to perform this action.
   */
  1: {message:"Unauthorized"},
  /**
   * The requested entity (escrow, proposal, subscription, ...) does not exist.
   */
  2: {message:"NotFound"},
  /**
   * One or more arguments failed validation (e.g. zero amount, bad address).
   */
  3: {message:"InvalidInput"},
  /**
   * The contract does not hold enough balance to satisfy the operation.
   */
  4: {message:"InsufficientFunds"},
  /**
   * The entity was already initialised; re-initialisation is rejected.
   */
  5: {message:"AlreadyInitialized"},
  /**
   * The entity was expected to be initialised but was not.
   */
  6: {message:"NotInitialized"},
  /**
   * An operation was attempted after its deadline elapsed.
   */
  7: {message:"DeadlineReached"},
  /**
   * A required token allowance was lower than the amount being spent.
   */
  8: {message:"InsufficientAllowance"},
  /**
   * An arithmetic operation overflowed.
   */
  9: {message:"ArithmeticOverflow"},
  /**
   * Contract-specific error that does not map to the categories above.
   */
  10: {message:"Custom"},
  /**
   * A SEP-41 token invocation failed (insufficient balance, missing or
   * deauthorized trustline, undeployed token contract, or token-logic
   * rejection). The raw token error discriminant is intentionally not
   * forwarded — callers cannot tell which contract produced a forwarded
   * code, so it is bucketed; the root cause remains visible in the
   * transaction's diagnostic events.
   */
  11: {message:"TokenTransferFailed"},
  /**
   * A cross-contract invocation failed (target reverted or host
   * abort). The target reverts are surfaced here so the caller can
   * distinguish them from token-transfer failures, and the invoking
   * transaction is left un-executed.
   */
  12: {message:"ContractInvocationFailed"},
  /**
   * The requested withdrawal would push a token's rolling-window total
   * past its configured withdrawal limit. Kept distinct from
   * [`ForgeError::InvalidInput`] so a caller can tell a policy rejection
   * (a valid withdrawal that is too large right now) from a malformed
   * argument.
   */
  13: {message:"WithdrawalLimitExceeded"},
  /**
   * A subscription is in the `PastDue` lapsed state and the requested
   * operation cannot be performed until a catch-up charge restores it to
   * `Active`. Kept distinct from [`ForgeError::DeadlineReached`] so a caller
   * can tell a lapsed billing state from an argument that was merely
   * too early.
   */
  14: {message:"SubscriptionPastDue"},
  /**
   * A proposer has reached the maximum allowed concurrent active proposals
   * or is within the proposer cooldown window.
   */
  15: {message:"ProposerCooldown"},
  /**
   * A seller's release request is waiting out its review window, so the
   * buyer cannot take the funds back by refunding. The buyer can approve
   * the release or raise a dispute instead. Kept distinct from
   * [`ForgeError::InvalidInput`] so a wallet can explain why the refund
   * was refused and offer the dispute path.
   */
  16: {message:"ReleasePending"},
  /**
   * The current lifecycle state does not allow the operation.
   */
  17: {message:"InvalidState"},
  /**
   * A tranche index passed to a per-tranche vesting operation is outside
   * the schedule's tranche table; inspect the recorded tranche count and
   * retry with a valid zero-based index.
   */
  18: {message:"TrancheIndexOutOfRange"},
  /**
   * The selected arbiter is not in the external arbiter registry (never
   * registered, or since removed). Kept distinct from
   * [`ForgeError::NotFound`] so a wallet can prompt for a different arbiter.
   */
  19: {message:"ArbiterNotRegistered"},
  /**
   * The arbiter is already present in the external arbiter registry.
   */
  20: {message:"ArbiterAlreadyRegistered"},
  /**
   * A proposer does not have enough effective voting power to create a proposal.
   */
  21: {message:"InsufficientProposerPower"},
  /**
   * A succeeded proposal was not executed within its configured grace period.
   */
  22: {message:"ProposalExpired"}
}

export interface Client {
  /**
   * Construct and simulate a migrate transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  migrate: ({admin}: {admin: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a upgrade transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  upgrade: ({admin, wasm_hash, target_version}: {admin: string, wasm_hash: Buffer, target_version: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a touch_ttl transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Permissionless keeper: bump the royalty and summary entries' TTL without changing
   * any state.
   *
   * Returns `ForgeError::NotFound` if no royalty configuration exists for `collection`.
   */
  touch_ttl: ({collection}: {collection: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a distribute transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Distribute the royalty share of `amount` from a sale of `collection`
   * in `token`.
   *
   * Requires the collection's authorization (the payer's authorization
   * covers the nested token transfer, exactly as `settle_sale`) and
   * `amount > 0`. Computes the split with
   * `split` — the same math as `settle_sale` — then transfers only the
   * royalty share from `payer` to the configured recipient **before any
   * settlement state is committed**. The `seller`'s net is *not*
   * transferred here: this is a standalone royalty settlement for cases
   * where the underlying sale/payment is handled outside `settle_sale`,
   * so the caller is responsible for paying the seller separately. The
   * net is still returned so the caller knows what the seller is owed.
   * A `Disabled` or zero-bps configuration transfers nothing (share is
   * zero) and settles in full to the seller by returning the full
   * amount. Token failures are bucketed into
   * [`ForgeError::TokenTransferFailed`], and any returned error rolls
   * the whole invocation back — a failed transfer never commits total
   */
  distribute: ({collection, token, payer, seller, amount}: {collection: string, token: string, payer: string, seller: string, amount: i128}, options?: MethodOptions) => Promise<AssembledTransaction<Result<i128>>>

  /**
   * Construct and simulate a quote_sale transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Quote the exact split a settlement of `amount` for `collection`
   * would apply (read-only view).
   *
   * Settle-parity: the quote runs the same validation order and the same
   * split derivation as the settlement entrypoints — configuration load
   * (`NotFound`), `amount > 0` (`InvalidInput`, mirroring
   * `distribute`/`settle_sale`), then `effective_bps` + `split` —
   * so the returned numbers are the settlement's own, rounding included.
   * Check `get_settlement_tokens` separately for token eligibility. A
   * `Disabled` configuration quotes at zero bps, matching `settle_sale`'s
   * settle-in-full behavior. No storage mutation, no authorization, no
   * events. The returned `is_paused` flag reports whether settlement is
   * currently blocked for the collection.
   */
  quote_sale: ({collection, amount}: {collection: string, amount: i128}, options?: MethodOptions) => Promise<AssembledTransaction<Result<SaleQuote>>>

  /**
   * Construct and simulate a get_royalty transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the live royalty configuration for `collection` (read-only view).
   *
   * A scheduled increase is reported by
   * [`MarketplaceRoyalties::get_pending_royalty`] until its `effective_at`
   * passes, and from then on is included here.
   */
  get_royalty: ({collection}: {collection: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<Royalty>>>

  /**
   * Construct and simulate a quote_sales transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Quote a batch of sales of `collection` (read-only view).
   *
   * Settle-parity: takes the same `sales` argument as `settle_sales` and
   * runs the same [`validate_batch`] and [`plan_batch`] code, so it fails
   * with the same errors — `NotFound`, `InvalidInput` for an empty or
   * oversized batch or a non-positive amount, and `ArithmeticOverflow`
   * from the split math or the aggregate summary check — and the returned
   * per-sale quotes and totals are the numbers `settle_sales` pays,
   * rounding included. Check `get_settlement_tokens` separately for token
   * eligibility. No authorization, no transfers, no events, and no storage
   * writes or TTL extensions.
   */
  quote_sales: ({collection, sales}: {collection: string, sales: Array<readonly [string, i128]>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<BatchQuote>>>

  /**
   * Construct and simulate a set_royalty transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Register or update a royalty configuration for `collection`.
   *
   * Requires the collection's authorization and `bps <= 10_000`
   * (100%). Re-registration updates the existing configuration in place.
   * Any pending recipient rotation for this collection is cleared.
   *
   * A rate increase over the live rate waits for the collection's
   * configured increase delay (see
   * [`MarketplaceRoyalties::set_royalty_increase_delay`]) and is recorded
   * as a [`PendingRoyalty`] instead; a first registration, a decrease, or
   * an unchanged rate applies at once and cancels any pending increase.
   */
  set_royalty: ({collection, recipient, bps}: {collection: string, recipient: string, bps: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a settle_sale transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Settle a sale of `collection` atomically in `token`.
   *
   * Requires the collection's authorization (as `distribute` does)
   * and the `payer`'s, which covers both nested token transfers. Requires
   * `amount > 0` and a stored configuration. The split is computed with
   * checked arithmetic, and both transfers run **before any settlement
   * state is committed**: the seller's net first, the royalty recipient
   * last, so a failed transfer can never leave the royalty recipient
   * partially paid. A `Disabled` or zero-bps configuration settles the
   * full amount to the seller in a single transfer. Token failures are
   * bucketed into [`ForgeError::TokenTransferFailed`], and any returned
   * error rolls the whole invocation back — including an earlier
   * successful transfer — so retrying after a failure never double-pays.
   * Use `settle_sales` to settle a batch of sales in one invocation.
   * A token outside a configured settlement allowlist returns
   * [`ForgeError::InvalidInput`] before any transfer.
   * A collection paused by `set_collection_paused` is rejected w
   */
  settle_sale: ({collection, token, payer, seller, amount}: {collection: string, token: string, payer: string, seller: string, amount: i128}, options?: MethodOptions) => Promise<AssembledTransaction<Result<Settlement>>>

  /**
   * Construct and simulate a settle_sales transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Settle a batch of sales of `collection` atomically in `token`.
   *
   * The collection and payer each authorize once. The payer's authorization
   * covers every nested token transfer. Each sale pays its seller, followed
   * by nonzero royalty shares in registration order. Duplicate addresses
   * receive each independently floored share.
   *
   * Missing configuration returns `NotFound`. Empty or oversized batches
   * and non-positive amounts return `InvalidInput`. All inputs and totals
   * are checked before transfers. A failure rolls back the whole batch.
   * On success the summary is committed once and settlements are returned
   * in sale order. A token outside a configured settlement allowlist
   * returns [`ForgeError::InvalidInput`] before any transfer.
   */
  settle_sales: ({collection, token, payer, sales}: {collection: string, token: string, payer: string, sales: Array<readonly [string, i128]>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<Array<Settlement>>>>

  /**
   * Construct and simulate a cancel_upgrade transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  cancel_upgrade: ({admin}: {admin: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a pending_upgrade transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  pending_upgrade: (options?: MethodOptions) => Promise<AssembledTransaction<Option<u32>>>

  /**
   * Construct and simulate a storage_version transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  storage_version: (options?: MethodOptions) => Promise<AssembledTransaction<u32>>

  /**
   * Construct and simulate a get_minimum_sale transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  get_minimum_sale: ({collection}: {collection: string}, options?: MethodOptions) => Promise<AssembledTransaction<i128>>

  /**
   * Construct and simulate a is_exempt_seller transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  is_exempt_seller: ({collection, seller}: {collection: string, seller: string}, options?: MethodOptions) => Promise<AssembledTransaction<boolean>>

  /**
   * Construct and simulate a set_minimum_sale transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  set_minimum_sale: ({collection, minimum}: {collection: string, minimum: i128}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a add_exempt_seller transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  add_exempt_seller: ({collection, seller}: {collection: string, seller: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_royalty_tiers transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the configured price-bracket royalty tiers for `collection`
   * (read-only view). Returns an empty vector when no tiers are set.
   */
  get_royalty_tiers: ({collection}: {collection: string}, options?: MethodOptions) => Promise<AssembledTransaction<Array<readonly [i128, u32]>>>

  /**
   * Construct and simulate a set_royalty_tiers transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Set or clear price-bracket royalty tiers `(min_amount, bps)` for
   * `collection`.
   *
   * Requires the collection's authorization. Passing an empty vector clears
   * any stored tiers and restores flat-rate behavior. A non-empty table
   * must start at minimum sale amount `1`, have strictly increasing minimum
   * amounts, have each `bps <= 10_000` (and within the collection's
   * configured max royalty cap), and contain at most [`MAX_ROYALTY_TIERS`]
   * entries.
   */
  set_royalty_tiers: ({collection, tiers}: {collection: string, tiers: Array<readonly [i128, u32]>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_exempt_sellers transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  get_exempt_sellers: ({collection}: {collection: string}, options?: MethodOptions) => Promise<AssembledTransaction<Array<string>>>

  /**
   * Construct and simulate a get_royalty_expiry transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the collection's optional royalty expiry timestamp.
   */
  get_royalty_expiry: ({collection}: {collection: string}, options?: MethodOptions) => Promise<AssembledTransaction<Option<u64>>>

  /**
   * Construct and simulate a get_royalty_splits transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the full recipient split for `collection` (read-only view).
   *
   * Uses the same split resolution as settlement: `DataKey::Splits` when
   * present, otherwise the legacy single-recipient `DataKey::Royalty`
   * record as a one-item list. Performs no storage writes or TTL bumps.
   */
  get_royalty_splits: ({collection}: {collection: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<Array<RoyaltyShare>>>>

  /**
   * Construct and simulate a preview_settlement transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Preview the stored split without authorization, transfers, events, or storage writes.
   * Each payment is floored independently. The residue is the difference from flooring
   * once at the aggregate rate and is already included in seller_net.
   */
  preview_settlement: ({collection, amount}: {collection: string, amount: i128}, options?: MethodOptions) => Promise<AssembledTransaction<Result<SettlementPreview>>>

  /**
   * Construct and simulate a set_exempt_sellers transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  set_exempt_sellers: ({collection, sellers}: {collection: string, sellers: Array<string>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a set_royalty_expiry transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Set or clear the collection's royalty expiry timestamp.
   *
   * Royalties apply only while the ledger timestamp is less than
   * `expires_at`. Passing `None` clears the expiry. Requires the
   * collection's authorization.
   */
  set_royalty_expiry: ({collection, expires_at}: {collection: string, expires_at: Option<u64>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a set_royalty_splits transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Replace a collection's split atomically. Zero-rate recipients are valid.
   * Any pending recipient rotations for this collection are cleared.
   */
  set_royalty_splits: ({collection, recipients}: {collection: string, recipients: Array<RoyaltyShare>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a clear_royalty_tiers transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Clear any configured price-bracket royalty tiers for `collection`,
   * restoring flat-rate behavior. Requires the collection's authorization.
   */
  clear_royalty_tiers: ({collection}: {collection: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_max_royalty_cap transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the collection-wide maximum royalty rate, defaulting to 10,000 BPS.
   */
  get_max_royalty_cap: ({collection}: {collection: string}, options?: MethodOptions) => Promise<AssembledTransaction<u32>>

  /**
   * Construct and simulate a get_pending_royalty transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the scheduled royalty increase for `collection`, if any, with the
   * timestamp it applies from (read-only view).
   *
   * Returns `None` when nothing is pending, and once `effective_at` has
   * passed: from then on the increase is the live rate reported by
   * [`MarketplaceRoyalties::get_royalty`]. Performs no storage writes.
   */
  get_pending_royalty: ({collection}: {collection: string}, options?: MethodOptions) => Promise<AssembledTransaction<Option<PendingRoyalty>>>

  /**
   * Construct and simulate a set_max_royalty_cap transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Set or update the collection-wide maximum royalty rate in basis points.
   */
  set_max_royalty_cap: ({collection, max_bps}: {collection: string, max_bps: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_pending_rotation transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Return the proposed new address for a pending rotation, or `None` when
   * no rotation is pending. No authorization required.
   */
  get_pending_rotation: ({collection, current}: {collection: string, current: string}, options?: MethodOptions) => Promise<AssembledTransaction<Option<string>>>

  /**
   * Construct and simulate a is_collection_paused transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read whether settlements are paused for `collection`.
   */
  is_collection_paused: ({collection}: {collection: string}, options?: MethodOptions) => Promise<AssembledTransaction<boolean>>

  /**
   * Construct and simulate a remove_exempt_seller transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  remove_exempt_seller: ({collection, seller}: {collection: string, seller: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_collection_config transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the collection's full royalty configuration in one result.
   *
   * Matches the individual read-only getters: `royalty`, `splits`,
   * `tiers`, `max_royalty_cap`, and every pending rotation for configured
   * recipients. Performs no storage writes, events, or TTL bumps.
   */
  get_collection_config: ({collection}: {collection: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<CollectionConfig>>>

  /**
   * Construct and simulate a get_settlement_tokens transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the configured settlement tokens without requiring authorization.
   * An empty list (including legacy collections) permits every token.
   */
  get_settlement_tokens: ({collection}: {collection: string}, options?: MethodOptions) => Promise<AssembledTransaction<Array<string>>>

  /**
   * Construct and simulate a set_collection_paused transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Pause or unpause settlements for `collection`.
   *
   * Requires the collection's authorization and an existing royalty
   * configuration. Quotes and previews remain available while paused.
   */
  set_collection_paused: ({collection, paused}: {collection: string, paused: boolean}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a set_settlement_tokens transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Replace a collection's settlement token allowlist. An empty list
   * clears the restriction. Requires the collection's authorization.
   */
  set_settlement_tokens: ({collection, tokens}: {collection: string, tokens: Array<string>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_recipient_earnings transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the lifetime royalty earnings for `recipient` in `token`
   * (read-only view). Returns zero before any payout in that token.
   */
  get_recipient_earnings: ({recipient, token}: {recipient: string, token: string}, options?: MethodOptions) => Promise<AssembledTransaction<i128>>

  /**
   * Construct and simulate a get_settlement_summary transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the cumulative settlement totals for `collection` (read-only
   * view). `NotFound` until the collection settles its first sale.
   */
  get_settlement_summary: ({collection}: {collection: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<SettlementSummary>>>

  /**
   * Construct and simulate a get_minimum_sale_amount transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  get_minimum_sale_amount: ({collection}: {collection: string}, options?: MethodOptions) => Promise<AssembledTransaction<i128>>

  /**
   * Construct and simulate a set_minimum_sale_amount transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  set_minimum_sale_amount: ({collection, minimum}: {collection: string, minimum: i128}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a validate_royalty_splits transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Dry run of [`Self::set_royalty_splits`]: the same validation, with no
   * authorization required and nothing written.
   */
  validate_royalty_splits: ({collection, recipients}: {collection: string, recipients: Array<RoyaltyShare>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a accept_recipient_rotation transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Accept a pending rotation for `collection`.
   *
   * Requires the proposed `new_recipient.require_auth()`. Replaces every
   * split entry belonging to `current` with `new_recipient`, preserving
   * bps and ordering. Also updates the legacy `Royalty` record when
   * `current` is its recipient. Clears the pending rotation on success.
   */
  accept_recipient_rotation: ({collection, current}: {collection: string, current: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a cancel_recipient_rotation transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Cancel a pending rotation for `collection`.
   *
   * Requires `current.require_auth()`. Returns `NotFound` when no rotation
   * is pending for `current`.
   */
  cancel_recipient_rotation: ({collection, current}: {collection: string, current: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_recipient_collections transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  get_recipient_collections: ({recipient, offset, limit}: {recipient: string, offset: u32, limit: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Result<Array<string>>>>

  /**
   * Construct and simulate a get_configured_collections transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * List configured collections, `limit` at a time, starting at `cursor`.
   * Performs no authorization, storage writes, or TTL bumps.
   */
  get_configured_collections: ({cursor, limit}: {cursor: u32, limit: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Result<CollectionPage>>>

  /**
   * Construct and simulate a get_max_royalty_recipients transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the maximum number of recipients allowed in a royalty split.
   */
  get_max_royalty_recipients: (options?: MethodOptions) => Promise<AssembledTransaction<u32>>

  /**
   * Construct and simulate a get_royalty_increase_delay transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the royalty-increase delay in seconds, defaulting to zero.
   */
  get_royalty_increase_delay: ({collection}: {collection: string}, options?: MethodOptions) => Promise<AssembledTransaction<u64>>

  /**
   * Construct and simulate a propose_recipient_rotation transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Propose a rotation of the royalty payout address for `collection`.
   *
   * Requires `current.require_auth()`. The collection must be configured and
   * `current` must be an existing royalty recipient. `new_recipient` must
   * differ from `current`. A new proposal overwrites any prior pending
   * rotation for the same `current` on the same collection.
   */
  propose_recipient_rotation: ({collection, current, new_recipient}: {collection: string, current: string, new_recipient: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a set_royalty_increase_delay transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Set how many seconds a royalty increase waits before it applies.
   *
   * Requires the collection's authorization and
   * `delay_secs <= MAX_ROYALTY_INCREASE_DELAY`; zero (the default) applies
   * increases immediately. Only increases scheduled afterwards use the new
   * delay; an increase already pending keeps its `effective_at`.
   */
  set_royalty_increase_delay: ({collection, delay_secs}: {collection: string, delay_secs: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_collections_for_recipient transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   */
  get_collections_for_recipient: ({recipient, offset, limit}: {recipient: string, offset: u32, limit: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Result<Array<string>>>>

  /**
   * Construct and simulate a get_settlement_summary_for_token transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read the cumulative settlement totals for `collection` and `token`
   * (read-only view). `NotFound` until the collection settles its first
   * sale in that token.
   */
  get_settlement_summary_for_token: ({collection, token}: {collection: string, token: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<TokenSettlementSummary>>>

}
export class Client extends ContractClient {
  static async deploy<T = Client>(
        /** Constructor/Initialization Args for the contract's `__constructor` method */
        {admin}: {admin: string},
    /** Options for initializing a Client as well as for calling a method, with extras specific to deploying. */
    options: MethodOptions &
      Omit<ContractClientOptions, "contractId"> & {
        /** The hash of the Wasm blob, which must already be installed on-chain. */
        wasmHash: Buffer | string;
        /** Salt used to generate the contract's ID. Passed through to {@link Operation.createCustomContract}. Default: random. */
        salt?: Buffer | Uint8Array;
        /** The format used to decode `wasmHash`, if it's provided as a string. */
        format?: "hex" | "base64";
      }
  ): Promise<AssembledTransaction<T>> {
    return ContractClient.deploy({admin}, options)
  }
  constructor(public readonly options: ContractClientOptions) {
    super(
      new ContractSpec([ "AAAAAQAAAcNUaGUgcXVvdGVzIGFuZCB0b3RhbHMgZm9yIGEgYmF0Y2ggb2Ygc2FsZXMsIGFzIHJldHVybmVkIGJ5CltgTWFya2V0cGxhY2VSb3lhbHRpZXM6OnF1b3RlX3NhbGVzYF0uCgpCYXRjaCBjb3VudGVycGFydCBvZiBbYFNhbGVRdW90ZWBdOiBgcXVvdGVzYCBob2xkcyBvbmUgW2BTYWxlUXVvdGVgXSBwZXIKc2FsZSBpbiByZXF1ZXN0IG9yZGVyLCBhbmQgdGhlIHRvdGFscyBhcmUgZXhhY3RseSB3aGF0IGEgYHNldHRsZV9zYWxlc2AKY2FsbCB3aXRoIHRoZSBzYW1lIGFyZ3VtZW50cyB3b3VsZCBhZGQgdG8gdGhlIGNvbGxlY3Rpb24ncwpbYFNldHRsZW1lbnRTdW1tYXJ5YF0gKGBncm9zc190b3RhbGAgdG8gYGdyb3NzX3ZvbHVtZWAsIGByb3lhbHR5X3RvdGFsYCB0bwpgcm95YWx0aWVzX3BhaWRgKS4gYHJveWFsdHlfdG90YWwgKyBzZWxsZXJfdG90YWwgPT0gZ3Jvc3NfdG90YWxgIGV4YWN0bHkuAAAAAAAAAAAKQmF0Y2hRdW90ZQAAAAAABQAAACZTdW0gb2YgZXZlcnkgc2FsZSBhbW91bnQgaW4gdGhlIGJhdGNoLgAAAAAAC2dyb3NzX3RvdGFsAAAAAAsAAAA7V2hldGhlciBzZXR0bGVtZW50IGlzIGN1cnJlbnRseSBwYXVzZWQgZm9yIHRoaXMgY29sbGVjdGlvbi4AAAAACWlzX3BhdXNlZAAAAAAAAAEAAAA5T25lIHF1b3RlIHBlciBzYWxlLCBpbiB0aGUgb3JkZXIgdGhlIHNhbGVzIHdlcmUgc3VwcGxpZWQuAAAAAAAABnF1b3RlcwAAAAAD6gAAB9AAAAAJU2FsZVF1b3RlAAAAAAAAO1N1bSBvZiBldmVyeSByb3lhbHR5IHNoYXJlIGFjcm9zcyBhbGwgc2FsZXMgYW5kIHJlY2lwaWVudHMuAAAAAA1yb3lhbHR5X3RvdGFsAAAAAAAACwAAADdTdW0gb2YgZXZlcnkgc2VsbGVyIG5ldDogYGdyb3NzX3RvdGFsIC0gcm95YWx0eV90b3RhbGAuAAAAAAxzZWxsZXJfdG90YWwAAAAL",
        "AAAAAQAAAD1Db21wbGV0ZSByZWFkLW9ubHkgY29uZmlndXJhdGlvbiBzbmFwc2hvdCBmb3Igb25lIGNvbGxlY3Rpb24uAAAAAAAAAAAAABBDb2xsZWN0aW9uQ29uZmlnAAAABQAAADVDb2xsZWN0aW9uLXdpZGUgbWF4aW11bSByb3lhbHR5IHJhdGUgaW4gYmFzaXMgcG9pbnRzLgAAAAAAAA9tYXhfcm95YWx0eV9jYXAAAAAABAAAAHRQZW5kaW5nIHJlY2lwaWVudCByb3RhdGlvbnMgYXMgYChjdXJyZW50LCBwcm9wb3NlZClgIHBhaXJzIGZvciBldmVyeQpjb25maWd1cmVkIHJlY2lwaWVudCB3aXRoIGEgcm90YXRpb24gaW4gZmxpZ2h0LgAAABFwZW5kaW5nX3JvdGF0aW9ucwAAAAAAA+oAAAPtAAAAAgAAABMAAAATAAAAKFRoZSBzdG9yZWQgcm95YWx0eSBjb25maWd1cmF0aW9uIHJlY29yZC4AAAAHcm95YWx0eQAAAAfQAAAAB1JveWFsdHkAAAAAO0V2ZXJ5IGNvbmZpZ3VyZWQgcmVjaXBpZW50IGFuZCByYXRlLCBpbiByZWdpc3RyYXRpb24gb3JkZXIuAAAAAAZzcGxpdHMAAAAAA+oAAAfQAAAADFJveWFsdHlTaGFyZQAAADhDb25maWd1cmVkIHByaWNlLWJyYWNrZXQgdGllcnM7IGVtcHR5IHdoZW4gbm9uZSBhcmUgc2V0LgAAAAV0aWVycwAAAAAAA+oAAAPtAAAAAgAAAAsAAAAE",
        "AAAAAQAAADtPbmUgcGFnZSBvZiB0aGUgY29sbGVjdGlvbnMgdGhhdCBoYXZlIHJveWFsdGllcyBjb25maWd1cmVkLgAAAAAAAAAADkNvbGxlY3Rpb25QYWdlAAAAAAACAAAANENvbGxlY3Rpb25zIGluIHRoZSBvcmRlciB0aGV5IHdlcmUgZmlyc3QgY29uZmlndXJlZC4AAAALY29sbGVjdGlvbnMAAAAD6gAAABMAAAA+Q3Vyc29yIGZvciB0aGUgbmV4dCBwYWdlLCBvciBgTm9uZWAgd2hlbiB0aGlzIGlzIHRoZSBsYXN0IG9uZS4AAAAAAAtuZXh0X2N1cnNvcgAAAAPoAAAABA==",
        "AAAAAQAAARFBIHJveWFsdHkgaW5jcmVhc2UgdGhhdCBoYXMgYmVlbiBzY2hlZHVsZWQgYnV0IG5vdCB5ZXQgYXBwbGllZCwgYXMKcmV0dXJuZWQgYnkgW2BNYXJrZXRwbGFjZVJveWFsdGllczo6Z2V0X3BlbmRpbmdfcm95YWx0eWBdLgoKVW50aWwgYGVmZmVjdGl2ZV9hdGAgKGxlZGdlciB0aW1lc3RhbXAsIHNlY29uZHMpIGV2ZXJ5IHNhbGUgc3RpbGwgc2V0dGxlcwphdCB0aGUgbGl2ZSByYXRlOyBmcm9tIGBlZmZlY3RpdmVfYXRgIG9uLCB0aGUgaW5jcmVhc2UgaXMgdGhlIGxpdmUgcmF0ZS4AAAAAAAAAAAAADlBlbmRpbmdSb3lhbHR5AAAAAAADAAAAQ1RvdGFsIHJhdGUgaW4gYmFzaXMgcG9pbnRzIHRoYXQgdGFrZXMgZWZmZWN0IChzdW0gb2YgYHJlY2lwaWVudHNgKS4AAAAAA2JwcwAAAAAEAAAAOkxlZGdlciB0aW1lc3RhbXAgZnJvbSB3aGljaCB0aGUgaW5jcmVhc2UgYXBwbGllcyB0byBzYWxlcy4AAAAAAAxlZmZlY3RpdmVfYXQAAAAGAAAAPVJlY2lwaWVudHMgYW5kIHJhdGVzIHRoYXQgdGFrZSBlZmZlY3QsIGluIHJlZ2lzdHJhdGlvbiBvcmRlci4AAAAAAAAKcmVjaXBpZW50cwAAAAAD6gAAB9AAAAAMUm95YWx0eVNoYXJl",
        "AAAAAQAAADBBIHJveWFsdHkgY29uZmlndXJhdGlvbiBmb3IgYSBzaW5nbGUgY29sbGVjdGlvbi4AAAAAAAAAB1JveWFsdHkAAAAABAAAACxSb3lhbHR5IHJhdGUgaW4gYmFzaXMgcG9pbnRzICgxMDAgYnBzID0gMSUpLgAAAANicHMAAAAABAAAADhDb2xsZWN0aW9uIChORlQgY29udHJhY3QpIHRoaXMgY29uZmlndXJhdGlvbiBhcHBsaWVzIHRvLgAAAApjb2xsZWN0aW9uAAAAAAATAAAAJUFkZHJlc3MgZW50aXRsZWQgdG8gcm95YWx0eSBwYXltZW50cy4AAAAAAAAJcmVjaXBpZW50AAAAAAAAEwAAADBXaGV0aGVyIHRoZSBjb25maWd1cmF0aW9uIGlzIGN1cnJlbnRseSBlbmZvcmNlZC4AAAAGc3RhdHVzAAAAAAfQAAAADVJveWFsdHlTdGF0dXMAAAA=",
        "AAAAAQAAAD1PbmUgcmVjaXBpZW50IGFuZCBpdHMgYmFzaXMtcG9pbnQgcmF0ZSBpbiBhIGNvbGxlY3Rpb24gc3BsaXQuAAAAAAAAAAAAAAxSb3lhbHR5U2hhcmUAAAACAAAAAAAAAANicHMAAAAABAAAAAAAAAAJcmVjaXBpZW50AAAAAAAAEw==",
        "AAAAAgAAADZMaWZlY3ljbGUgc3RhdGUgb2YgYSByZWdpc3RlcmVkIHJveWFsdHkgY29uZmlndXJhdGlvbi4AAAAAAAAAAAANUm95YWx0eVN0YXR1cwAAAAAAAAIAAAAAAAAAHEFjdGl2ZSBhbmQgYXBwbGllZCB0byBzYWxlcy4AAAAGQWN0aXZlAAAAAAAAAAAALURpc2FibGVkOyBzYWxlcyBzZXR0bGUgdG8gdGhlIHNlbGxlciBpbiBmdWxsLgAAAAAAAAhEaXNhYmxlZA==",
        "AAAAAQAAAepUaGUgc3BsaXQgb25lIHNhbGUgb2YgYSBjb2xsZWN0aW9uIHdvdWxkIGFwcGx5IGF0IHNldHRsZW1lbnQgdGltZSwgYXMKcmV0dXJuZWQgYnkgW2BNYXJrZXRwbGFjZVJveWFsdGllczo6cXVvdGVfc2FsZWBdLiBGb3IgYSBzcGxpdCBjb25maWcsCmByb3lhbHR5X2Ftb3VudGAgc3VtcyB0aGUgaW5kZXBlbmRlbnRseSBmbG9vcmVkIHNoYXJlIGZvciBlYWNoIHJlY2lwaWVudC4KClBlci1zYWxlIGNvdW50ZXJwYXJ0IG9mIFtgU2V0dGxlbWVudFN1bW1hcnlgXTogd2hlcmUgdGhlIHN1bW1hcnkKYWNjdW11bGF0ZXMgd2hhdCAqd2FzKiBzZXR0bGVkLCBhIHF1b3RlIGRlcml2ZXMgd2hhdCBvbmUgc2V0dGxlbWVudAoqd291bGQqIG1vdmUuIGByb3lhbHR5X2Ftb3VudCArIHNlbGxlcl9uZXQgPT0gZ3Jvc3NgIGV4YWN0bHkg4oCUIHRoZQpmbG9vci1yb3VuZGluZyByZW1haW5kZXIgc3RheXMgd2l0aCB0aGUgc2VsbGVyLCBhcyBpbiBldmVyeSBzZXR0bGVkCnNhbGUuAAAAAAAAAAAACVNhbGVRdW90ZQAAAAAAAAYAAAArVGhlIHNhbGUgYW1vdW50IHRoZSBxdW90ZSB3YXMgY29tcHV0ZWQgZm9yLgAAAAAFZ3Jvc3MAAAAAAAALAAAAO1doZXRoZXIgc2V0dGxlbWVudCBpcyBjdXJyZW50bHkgcGF1c2VkIGZvciB0aGlzIGNvbGxlY3Rpb24uAAAAAAlpc19wYXVzZWQAAAAAAAABAAAAQ01pbmltdW0gYWNjZXB0ZWQgc2FsZSBhbW91bnQsIG9yIGAwYCB3aGVuIG5vIG1pbmltdW0gaXMgY29uZmlndXJlZC4AAAAAE21pbmltdW1fc2FsZV9hbW91bnQAAAAACwAAAIRSb3lhbHR5IHNoYXJlOiBgZ3Jvc3MgKiByb3lhbHR5X2JwcyAvIDEwXzAwMGAsIGZsb29yZWQg4oCUIHRoZSBleGFjdAphbW91bnQgYSBzZXR0bGVtZW50IHdvdWxkIHRyYW5zZmVyIHRvIHRoZSBjb25maWd1cmVkIHJlY2lwaWVudC4AAAAOcm95YWx0eV9hbW91bnQAAAAAAAsAAAChRWZmZWN0aXZlIHJveWFsdHkgcmF0ZSBhcHBsaWVkLCBpbiBiYXNpcyBwb2ludHMuIFplcm8gZm9yIGEKYERpc2FibGVkYCBjb25maWd1cmF0aW9uIOKAlCBtYXRjaGluZyBgc2V0dGxlX3NhbGVgLCB3aGljaCBzZXR0bGVzCnN1Y2ggYSBzYWxlIGluIGZ1bGwgdG8gdGhlIHNlbGxlci4AAAAAAAALcm95YWx0eV9icHMAAAAABAAAAGZTZWxsZXIncyBuZXQ6IGBncm9zcyAtIHJveWFsdHlfYW1vdW50YCDigJQgdGhlIGV4YWN0IGFtb3VudCBhCnNldHRsZW1lbnQgd291bGQgdHJhbnNmZXIgdG8gdGhlIHNlbGxlci4AAAAAAApzZWxsZXJfbmV0AAAAAAAL",
        "AAAAAQAAANdUaGUgYWdncmVnYXRlIHJveWFsdHkgYW1vdW50IGFuZCBzZWxsZXIgYW1vdW50IGZvciBvbmUgYXRvbWljIHNldHRsZW1lbnQ6Cm9uZSBgc2V0dGxlX3NhbGVgIGludm9jYXRpb24sIG9yIG9uZSBzYWxlIG9mIGEgYHNldHRsZV9zYWxlc2AgYmF0Y2guCmByb3lhbHR5X3NoYXJlYCBhZ2dyZWdhdGVzIGV2ZXJ5IHJlY2lwaWVudCdzIHNlcGFyYXRlbHkgZmxvb3JlZCBwYXltZW50LgAAAAAAAAAAClNldHRsZW1lbnQAAAAAAAIAAAA+VG90YWwgYW1vdW50IHRyYW5zZmVycmVkIHRvIGFsbCBjb25maWd1cmVkIHJveWFsdHkgcmVjaXBpZW50cy4AAAAAAA1yb3lhbHR5X3NoYXJlAAAAAAAACwAAACFBbW91bnQgdHJhbnNmZXJyZWQgdG8gdGhlIHNlbGxlci4AAAAAAAAKc2VsbGVyX25ldAAAAAAACw==",
        "AAAAAQAAAENSZWFkLW9ubHkgYnJlYWtkb3duIG9mIGEgc2FsZSB1c2luZyB0aGUgY3VycmVudGx5IHJlZ2lzdGVyZWQgc3BsaXQuAAAAAAAAAAARU2V0dGxlbWVudFByZXZpZXcAAAAAAAAGAAAAHVNhbGUgYW1vdW50IGJlZm9yZSByb3lhbHRpZXMuAAAAAAAABWdyb3NzAAAAAAAACwAAADtXaGV0aGVyIHNldHRsZW1lbnQgaXMgY3VycmVudGx5IHBhdXNlZCBmb3IgdGhpcyBjb2xsZWN0aW9uLgAAAAAJaXNfcGF1c2VkAAAAAAAAAQAAAFVSZWNpcGllbnRzIGFuZCB0aGVpciBmbG9vcmVkIHBheW1lbnRzIGluIHJlZ2lzdHJhdGlvbiBvcmRlciwgaW5jbHVkaW5nIHplcm8gcGF5bWVudHMuAAAAAAAACnJlY2lwaWVudHMAAAAAA+oAAAPtAAAAAgAAABMAAAALAAAAfUFnZ3JlZ2F0ZS1yYXRlIGZsb29yZWQgcm95YWx0eSBtaW51cyB0aGUgc3VtIG9mIGluZGl2aWR1YWxseSBmbG9vcmVkIHBheW1lbnRzLgpUaGlzIGFtb3VudCBpcyBhbHJlYWR5IGluY2x1ZGVkIGluIHNlbGxlcl9uZXQuAAAAAAAAEHJvdW5kaW5nX3Jlc2lkdWUAAAALAAAAHlN1bSBvZiBhbGwgcmVjaXBpZW50IHBheW1lbnRzLgAAAAAADnJveWFsdHlfYW1vdW50AAAAAAALAAAAJEdyb3NzIGFtb3VudCBtaW51cyByb3lhbHR5IHBheW1lbnRzLgAAAApzZWxsZXJfbmV0AAAAAAAL",
        "AAAAAQAAADBDdW11bGF0aXZlIHNldHRsZW1lbnQgdG90YWxzIGZvciBvbmUgY29sbGVjdGlvbi4AAAAAAAAAEVNldHRsZW1lbnRTdW1tYXJ5AAAAAAAAAwAAACFTdW0gb2YgZXZlcnkgc2V0dGxlZCBzYWxlIGFtb3VudC4AAAAAAAAMZ3Jvc3Nfdm9sdW1lAAAACwAAAD1TdW0gb2YgZXZlcnkgcm95YWx0eSBzaGFyZSB0cmFuc2ZlcnJlZCBhY3Jvc3MgYWxsIHJlY2lwaWVudHMuAAAAAAAADnJveWFsdGllc19wYWlkAAAAAAALAAAAH051bWJlciBvZiBzYWxlcyBzZXR0bGVkIHNvIGZhci4AAAAABXNhbGVzAAAAAAAABA==",
        "AAAAAQAAAEVDdW11bGF0aXZlIHNldHRsZW1lbnQgdG90YWxzIGZvciBvbmUgY29sbGVjdGlvbiBhbmQgc2V0dGxlbWVudCB0b2tlbi4AAAAAAAAAAAAAFlRva2VuU2V0dGxlbWVudFN1bW1hcnkAAAAAAAQAAAAsU3VtIG9mIGV2ZXJ5IHNldHRsZWQgc2FsZSBhbW91bnQgaW4gYHRva2VuYC4AAAAMZ3Jvc3Nfdm9sdW1lAAAACwAAADJTdW0gb2YgZXZlcnkgcm95YWx0eSBzaGFyZSB0cmFuc2ZlcnJlZCBpbiBgdG9rZW5gLgAAAAAADnJveWFsdGllc19wYWlkAAAAAAALAAAAKk51bWJlciBvZiBzYWxlcyBzZXR0bGVkIHNvIGZhciBpbiBgdG9rZW5gLgAAAAAABXNhbGVzAAAAAAAABAAAAC5Ub2tlbiB3aG9zZSBzZXR0bGVtZW50cyB0aGVzZSB0b3RhbHMgZGVzY3JpYmUuAAAAAAAFdG9rZW4AAAAAAAAT",
        "AAAAAAAAAAAAAAANX19jb25zdHJ1Y3RvcgAAAAAAAAEAAAAAAAAABWFkbWluAAAAAAAAEwAAAAA=",
        "AAAAAAAAATlBY2NlcHQgYSBwZW5kaW5nIHJvdGF0aW9uIGZvciBgY29sbGVjdGlvbmAuCgpSZXF1aXJlcyB0aGUgcHJvcG9zZWQgYG5ld19yZWNpcGllbnQucmVxdWlyZV9hdXRoKClgLiBSZXBsYWNlcyBldmVyeQpzcGxpdCBlbnRyeSBiZWxvbmdpbmcgdG8gYGN1cnJlbnRgIHdpdGggYG5ld19yZWNpcGllbnRgLCBwcmVzZXJ2aW5nCmJwcyBhbmQgb3JkZXJpbmcuIEFsc28gdXBkYXRlcyB0aGUgbGVnYWN5IGBSb3lhbHR5YCByZWNvcmQgd2hlbgpgY3VycmVudGAgaXMgaXRzIHJlY2lwaWVudC4gQ2xlYXJzIHRoZSBwZW5kaW5nIHJvdGF0aW9uIG9uIHN1Y2Nlc3MuAAAAAAAAGWFjY2VwdF9yZWNpcGllbnRfcm90YXRpb24AAAAAAAACAAAAAAAAAApjb2xsZWN0aW9uAAAAAAATAAAAAAAAAAdjdXJyZW50AAAAABMAAAABAAAD6QAAAAIAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAAAAAAARYWRkX2V4ZW1wdF9zZWxsZXIAAAAAAAACAAAAAAAAAApjb2xsZWN0aW9uAAAAAAATAAAAAAAAAAZzZWxsZXIAAAAAABMAAAABAAAD6QAAAAIAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAI1DYW5jZWwgYSBwZW5kaW5nIHJvdGF0aW9uIGZvciBgY29sbGVjdGlvbmAuCgpSZXF1aXJlcyBgY3VycmVudC5yZXF1aXJlX2F1dGgoKWAuIFJldHVybnMgYE5vdEZvdW5kYCB3aGVuIG5vIHJvdGF0aW9uCmlzIHBlbmRpbmcgZm9yIGBjdXJyZW50YC4AAAAAAAAZY2FuY2VsX3JlY2lwaWVudF9yb3RhdGlvbgAAAAAAAAIAAAAAAAAACmNvbGxlY3Rpb24AAAAAABMAAAAAAAAAB2N1cnJlbnQAAAAAEwAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAAAAAAAOY2FuY2VsX3VwZ3JhZGUAAAAAAAEAAAAAAAAABWFkbWluAAAAAAAAEwAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAIlDbGVhciBhbnkgY29uZmlndXJlZCBwcmljZS1icmFja2V0IHJveWFsdHkgdGllcnMgZm9yIGBjb2xsZWN0aW9uYCwKcmVzdG9yaW5nIGZsYXQtcmF0ZSBiZWhhdmlvci4gUmVxdWlyZXMgdGhlIGNvbGxlY3Rpb24ncyBhdXRob3JpemF0aW9uLgAAAAAAABNjbGVhcl9yb3lhbHR5X3RpZXJzAAAAAAEAAAAAAAAACmNvbGxlY3Rpb24AAAAAABMAAAABAAAD6QAAAAIAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAABABEaXN0cmlidXRlIHRoZSByb3lhbHR5IHNoYXJlIG9mIGBhbW91bnRgIGZyb20gYSBzYWxlIG9mIGBjb2xsZWN0aW9uYAppbiBgdG9rZW5gLgoKUmVxdWlyZXMgdGhlIGNvbGxlY3Rpb24ncyBhdXRob3JpemF0aW9uICh0aGUgcGF5ZXIncyBhdXRob3JpemF0aW9uCmNvdmVycyB0aGUgbmVzdGVkIHRva2VuIHRyYW5zZmVyLCBleGFjdGx5IGFzIGBzZXR0bGVfc2FsZWApIGFuZApgYW1vdW50ID4gMGAuIENvbXB1dGVzIHRoZSBzcGxpdCB3aXRoCmBzcGxpdGAg4oCUIHRoZSBzYW1lIG1hdGggYXMgYHNldHRsZV9zYWxlYCDigJQgdGhlbiB0cmFuc2ZlcnMgb25seSB0aGUKcm95YWx0eSBzaGFyZSBmcm9tIGBwYXllcmAgdG8gdGhlIGNvbmZpZ3VyZWQgcmVjaXBpZW50ICoqYmVmb3JlIGFueQpzZXR0bGVtZW50IHN0YXRlIGlzIGNvbW1pdHRlZCoqLiBUaGUgYHNlbGxlcmAncyBuZXQgaXMgKm5vdCoKdHJhbnNmZXJyZWQgaGVyZTogdGhpcyBpcyBhIHN0YW5kYWxvbmUgcm95YWx0eSBzZXR0bGVtZW50IGZvciBjYXNlcwp3aGVyZSB0aGUgdW5kZXJseWluZyBzYWxlL3BheW1lbnQgaXMgaGFuZGxlZCBvdXRzaWRlIGBzZXR0bGVfc2FsZWAsCnNvIHRoZSBjYWxsZXIgaXMgcmVzcG9uc2libGUgZm9yIHBheWluZyB0aGUgc2VsbGVyIHNlcGFyYXRlbHkuIFRoZQpuZXQgaXMgc3RpbGwgcmV0dXJuZWQgc28gdGhlIGNhbGxlciBrbm93cyB3aGF0IHRoZSBzZWxsZXIgaXMgb3dlZC4KQSBgRGlzYWJsZWRgIG9yIHplcm8tYnBzIGNvbmZpZ3VyYXRpb24gdHJhbnNmZXJzIG5vdGhpbmcgKHNoYXJlIGlzCnplcm8pIGFuZCBzZXR0bGVzIGluIGZ1bGwgdG8gdGhlIHNlbGxlciBieSByZXR1cm5pbmcgdGhlIGZ1bGwKYW1vdW50LiBUb2tlbiBmYWlsdXJlcyBhcmUgYnVja2V0ZWQgaW50bwpbYEZvcmdlRXJyb3I6OlRva2VuVHJhbnNmZXJGYWlsZWRgXSwgYW5kIGFueSByZXR1cm5lZCBlcnJvciByb2xscwp0aGUgd2hvbGUgaW52b2NhdGlvbiBiYWNrIOKAlCBhIGZhaWxlZCB0cmFuc2ZlciBuZXZlciBjb21taXRzIHRvdGFsAAAACmRpc3RyaWJ1dGUAAAAAAAUAAAAAAAAACmNvbGxlY3Rpb24AAAAAABMAAAAAAAAABXRva2VuAAAAAAAAEwAAAAAAAAAFcGF5ZXIAAAAAAAATAAAAAAAAAAZzZWxsZXIAAAAAABMAAAAAAAAABmFtb3VudAAAAAAACwAAAAEAAAPpAAAACwAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAQNSZWFkIHRoZSBjb2xsZWN0aW9uJ3MgZnVsbCByb3lhbHR5IGNvbmZpZ3VyYXRpb24gaW4gb25lIHJlc3VsdC4KCk1hdGNoZXMgdGhlIGluZGl2aWR1YWwgcmVhZC1vbmx5IGdldHRlcnM6IGByb3lhbHR5YCwgYHNwbGl0c2AsCmB0aWVyc2AsIGBtYXhfcm95YWx0eV9jYXBgLCBhbmQgZXZlcnkgcGVuZGluZyByb3RhdGlvbiBmb3IgY29uZmlndXJlZApyZWNpcGllbnRzLiBQZXJmb3JtcyBubyBzdG9yYWdlIHdyaXRlcywgZXZlbnRzLCBvciBUVEwgYnVtcHMuAAAAABVnZXRfY29sbGVjdGlvbl9jb25maWcAAAAAAAABAAAAAAAAAApjb2xsZWN0aW9uAAAAAAATAAAAAQAAA+kAAAfQAAAAEENvbGxlY3Rpb25Db25maWcAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAAAAAAAdZ2V0X2NvbGxlY3Rpb25zX2Zvcl9yZWNpcGllbnQAAAAAAAADAAAAAAAAAAlyZWNpcGllbnQAAAAAAAATAAAAAAAAAAZvZmZzZXQAAAAAAAQAAAAAAAAABWxpbWl0AAAAAAAABAAAAAEAAAPpAAAD6gAAABMAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAH5MaXN0IGNvbmZpZ3VyZWQgY29sbGVjdGlvbnMsIGBsaW1pdGAgYXQgYSB0aW1lLCBzdGFydGluZyBhdCBgY3Vyc29yYC4KUGVyZm9ybXMgbm8gYXV0aG9yaXphdGlvbiwgc3RvcmFnZSB3cml0ZXMsIG9yIFRUTCBidW1wcy4AAAAAABpnZXRfY29uZmlndXJlZF9jb2xsZWN0aW9ucwAAAAAAAgAAAAAAAAAGY3Vyc29yAAAAAAAEAAAAAAAAAAVsaW1pdAAAAAAAAAQAAAABAAAD6QAAB9AAAAAOQ29sbGVjdGlvblBhZ2UAAAAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAAAAAAASZ2V0X2V4ZW1wdF9zZWxsZXJzAAAAAAABAAAAAAAAAApjb2xsZWN0aW9uAAAAAAATAAAAAQAAA+oAAAAT",
        "AAAAAAAAAEhSZWFkIHRoZSBjb2xsZWN0aW9uLXdpZGUgbWF4aW11bSByb3lhbHR5IHJhdGUsIGRlZmF1bHRpbmcgdG8gMTAsMDAwIEJQUy4AAAATZ2V0X21heF9yb3lhbHR5X2NhcAAAAAABAAAAAAAAAApjb2xsZWN0aW9uAAAAAAATAAAAAQAAAAQ=",
        "AAAAAAAAAEFSZWFkIHRoZSBtYXhpbXVtIG51bWJlciBvZiByZWNpcGllbnRzIGFsbG93ZWQgaW4gYSByb3lhbHR5IHNwbGl0LgAAAAAAABpnZXRfbWF4X3JveWFsdHlfcmVjaXBpZW50cwAAAAAAAAAAAAEAAAAE",
        "AAAAAAAAAAAAAAAQZ2V0X21pbmltdW1fc2FsZQAAAAEAAAAAAAAACmNvbGxlY3Rpb24AAAAAABMAAAABAAAACw==",
        "AAAAAAAAAAAAAAAXZ2V0X21pbmltdW1fc2FsZV9hbW91bnQAAAAAAQAAAAAAAAAKY29sbGVjdGlvbgAAAAAAEwAAAAEAAAAL",
        "AAAAAAAAAHlSZXR1cm4gdGhlIHByb3Bvc2VkIG5ldyBhZGRyZXNzIGZvciBhIHBlbmRpbmcgcm90YXRpb24sIG9yIGBOb25lYCB3aGVuCm5vIHJvdGF0aW9uIGlzIHBlbmRpbmcuIE5vIGF1dGhvcml6YXRpb24gcmVxdWlyZWQuAAAAAAAAFGdldF9wZW5kaW5nX3JvdGF0aW9uAAAAAgAAAAAAAAAKY29sbGVjdGlvbgAAAAAAEwAAAAAAAAAHY3VycmVudAAAAAATAAAAAQAAA+gAAAAT",
        "AAAAAAAAATlSZWFkIHRoZSBzY2hlZHVsZWQgcm95YWx0eSBpbmNyZWFzZSBmb3IgYGNvbGxlY3Rpb25gLCBpZiBhbnksIHdpdGggdGhlCnRpbWVzdGFtcCBpdCBhcHBsaWVzIGZyb20gKHJlYWQtb25seSB2aWV3KS4KClJldHVybnMgYE5vbmVgIHdoZW4gbm90aGluZyBpcyBwZW5kaW5nLCBhbmQgb25jZSBgZWZmZWN0aXZlX2F0YCBoYXMKcGFzc2VkOiBmcm9tIHRoZW4gb24gdGhlIGluY3JlYXNlIGlzIHRoZSBsaXZlIHJhdGUgcmVwb3J0ZWQgYnkKW2BNYXJrZXRwbGFjZVJveWFsdGllczo6Z2V0X3JveWFsdHlgXS4gUGVyZm9ybXMgbm8gc3RvcmFnZSB3cml0ZXMuAAAAAAAAE2dldF9wZW5kaW5nX3JveWFsdHkAAAAAAQAAAAAAAAAKY29sbGVjdGlvbgAAAAAAEwAAAAEAAAPoAAAH0AAAAA5QZW5kaW5nUm95YWx0eQAA",
        "AAAAAAAAAAAAAAAZZ2V0X3JlY2lwaWVudF9jb2xsZWN0aW9ucwAAAAAAAAMAAAAAAAAACXJlY2lwaWVudAAAAAAAABMAAAAAAAAABm9mZnNldAAAAAAABAAAAAAAAAAFbGltaXQAAAAAAAAEAAAAAQAAA+kAAAPqAAAAEwAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAH1SZWFkIHRoZSBsaWZldGltZSByb3lhbHR5IGVhcm5pbmdzIGZvciBgcmVjaXBpZW50YCBpbiBgdG9rZW5gCihyZWFkLW9ubHkgdmlldykuIFJldHVybnMgemVybyBiZWZvcmUgYW55IHBheW91dCBpbiB0aGF0IHRva2VuLgAAAAAAABZnZXRfcmVjaXBpZW50X2Vhcm5pbmdzAAAAAAACAAAAAAAAAAlyZWNpcGllbnQAAAAAAAATAAAAAAAAAAV0b2tlbgAAAAAAABMAAAABAAAACw==",
        "AAAAAAAAAN1SZWFkIHRoZSBsaXZlIHJveWFsdHkgY29uZmlndXJhdGlvbiBmb3IgYGNvbGxlY3Rpb25gIChyZWFkLW9ubHkgdmlldykuCgpBIHNjaGVkdWxlZCBpbmNyZWFzZSBpcyByZXBvcnRlZCBieQpbYE1hcmtldHBsYWNlUm95YWx0aWVzOjpnZXRfcGVuZGluZ19yb3lhbHR5YF0gdW50aWwgaXRzIGBlZmZlY3RpdmVfYXRgCnBhc3NlcywgYW5kIGZyb20gdGhlbiBvbiBpcyBpbmNsdWRlZCBoZXJlLgAAAAAAAAtnZXRfcm95YWx0eQAAAAABAAAAAAAAAApjb2xsZWN0aW9uAAAAAAATAAAAAQAAA+kAAAfQAAAAB1JveWFsdHkAAAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAADhSZWFkIHRoZSBjb2xsZWN0aW9uJ3Mgb3B0aW9uYWwgcm95YWx0eSBleHBpcnkgdGltZXN0YW1wLgAAABJnZXRfcm95YWx0eV9leHBpcnkAAAAAAAEAAAAAAAAACmNvbGxlY3Rpb24AAAAAABMAAAABAAAD6AAAAAY=",
        "AAAAAAAAAD9SZWFkIHRoZSByb3lhbHR5LWluY3JlYXNlIGRlbGF5IGluIHNlY29uZHMsIGRlZmF1bHRpbmcgdG8gemVyby4AAAAAGmdldF9yb3lhbHR5X2luY3JlYXNlX2RlbGF5AAAAAAABAAAAAAAAAApjb2xsZWN0aW9uAAAAAAATAAAAAQAAAAY=",
        "AAAAAAAAAQxSZWFkIHRoZSBmdWxsIHJlY2lwaWVudCBzcGxpdCBmb3IgYGNvbGxlY3Rpb25gIChyZWFkLW9ubHkgdmlldykuCgpVc2VzIHRoZSBzYW1lIHNwbGl0IHJlc29sdXRpb24gYXMgc2V0dGxlbWVudDogYERhdGFLZXk6OlNwbGl0c2Agd2hlbgpwcmVzZW50LCBvdGhlcndpc2UgdGhlIGxlZ2FjeSBzaW5nbGUtcmVjaXBpZW50IGBEYXRhS2V5OjpSb3lhbHR5YApyZWNvcmQgYXMgYSBvbmUtaXRlbSBsaXN0LiBQZXJmb3JtcyBubyBzdG9yYWdlIHdyaXRlcyBvciBUVEwgYnVtcHMuAAAAEmdldF9yb3lhbHR5X3NwbGl0cwAAAAAAAQAAAAAAAAAKY29sbGVjdGlvbgAAAAAAEwAAAAEAAAPpAAAD6gAAB9AAAAAMUm95YWx0eVNoYXJlAAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAAIFSZWFkIHRoZSBjb25maWd1cmVkIHByaWNlLWJyYWNrZXQgcm95YWx0eSB0aWVycyBmb3IgYGNvbGxlY3Rpb25gCihyZWFkLW9ubHkgdmlldykuIFJldHVybnMgYW4gZW1wdHkgdmVjdG9yIHdoZW4gbm8gdGllcnMgYXJlIHNldC4AAAAAAAARZ2V0X3JveWFsdHlfdGllcnMAAAAAAAABAAAAAAAAAApjb2xsZWN0aW9uAAAAAAATAAAAAQAAA+oAAAPtAAAAAgAAAAsAAAAE",
        "AAAAAAAAAIBSZWFkIHRoZSBjdW11bGF0aXZlIHNldHRsZW1lbnQgdG90YWxzIGZvciBgY29sbGVjdGlvbmAgKHJlYWQtb25seQp2aWV3KS4gYE5vdEZvdW5kYCB1bnRpbCB0aGUgY29sbGVjdGlvbiBzZXR0bGVzIGl0cyBmaXJzdCBzYWxlLgAAABZnZXRfc2V0dGxlbWVudF9zdW1tYXJ5AAAAAAABAAAAAAAAAApjb2xsZWN0aW9uAAAAAAATAAAAAQAAA+kAAAfQAAAAEVNldHRsZW1lbnRTdW1tYXJ5AAAAAAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAAJpSZWFkIHRoZSBjdW11bGF0aXZlIHNldHRsZW1lbnQgdG90YWxzIGZvciBgY29sbGVjdGlvbmAgYW5kIGB0b2tlbmAKKHJlYWQtb25seSB2aWV3KS4gYE5vdEZvdW5kYCB1bnRpbCB0aGUgY29sbGVjdGlvbiBzZXR0bGVzIGl0cyBmaXJzdApzYWxlIGluIHRoYXQgdG9rZW4uAAAAAAAgZ2V0X3NldHRsZW1lbnRfc3VtbWFyeV9mb3JfdG9rZW4AAAACAAAAAAAAAApjb2xsZWN0aW9uAAAAAAATAAAAAAAAAAV0b2tlbgAAAAAAABMAAAABAAAD6QAAB9AAAAAWVG9rZW5TZXR0bGVtZW50U3VtbWFyeQAAAAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAAIhSZWFkIHRoZSBjb25maWd1cmVkIHNldHRsZW1lbnQgdG9rZW5zIHdpdGhvdXQgcmVxdWlyaW5nIGF1dGhvcml6YXRpb24uCkFuIGVtcHR5IGxpc3QgKGluY2x1ZGluZyBsZWdhY3kgY29sbGVjdGlvbnMpIHBlcm1pdHMgZXZlcnkgdG9rZW4uAAAAFWdldF9zZXR0bGVtZW50X3Rva2VucwAAAAAAAAEAAAAAAAAACmNvbGxlY3Rpb24AAAAAABMAAAABAAAD6gAAABM=",
        "AAAAAAAAADVSZWFkIHdoZXRoZXIgc2V0dGxlbWVudHMgYXJlIHBhdXNlZCBmb3IgYGNvbGxlY3Rpb25gLgAAAAAAABRpc19jb2xsZWN0aW9uX3BhdXNlZAAAAAEAAAAAAAAACmNvbGxlY3Rpb24AAAAAABMAAAABAAAAAQ==",
        "AAAAAAAAAAAAAAAQaXNfZXhlbXB0X3NlbGxlcgAAAAIAAAAAAAAACmNvbGxlY3Rpb24AAAAAABMAAAAAAAAABnNlbGxlcgAAAAAAEwAAAAEAAAAB",
        "AAAAAAAAAAAAAAAHbWlncmF0ZQAAAAABAAAAAAAAAAVhZG1pbgAAAAAAABMAAAABAAAD6QAAAAIAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAAAAAAAPcGVuZGluZ191cGdyYWRlAAAAAAAAAAABAAAD6AAAAAQ=",
        "AAAAAAAAAOpQcmV2aWV3IHRoZSBzdG9yZWQgc3BsaXQgd2l0aG91dCBhdXRob3JpemF0aW9uLCB0cmFuc2ZlcnMsIGV2ZW50cywgb3Igc3RvcmFnZSB3cml0ZXMuCkVhY2ggcGF5bWVudCBpcyBmbG9vcmVkIGluZGVwZW5kZW50bHkuIFRoZSByZXNpZHVlIGlzIHRoZSBkaWZmZXJlbmNlIGZyb20gZmxvb3JpbmcKb25jZSBhdCB0aGUgYWdncmVnYXRlIHJhdGUgYW5kIGlzIGFscmVhZHkgaW5jbHVkZWQgaW4gc2VsbGVyX25ldC4AAAAAABJwcmV2aWV3X3NldHRsZW1lbnQAAAAAAAIAAAAAAAAACmNvbGxlY3Rpb24AAAAAABMAAAAAAAAABmFtb3VudAAAAAAACwAAAAEAAAPpAAAH0AAAABFTZXR0bGVtZW50UHJldmlldwAAAAAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAU1Qcm9wb3NlIGEgcm90YXRpb24gb2YgdGhlIHJveWFsdHkgcGF5b3V0IGFkZHJlc3MgZm9yIGBjb2xsZWN0aW9uYC4KClJlcXVpcmVzIGBjdXJyZW50LnJlcXVpcmVfYXV0aCgpYC4gVGhlIGNvbGxlY3Rpb24gbXVzdCBiZSBjb25maWd1cmVkIGFuZApgY3VycmVudGAgbXVzdCBiZSBhbiBleGlzdGluZyByb3lhbHR5IHJlY2lwaWVudC4gYG5ld19yZWNpcGllbnRgIG11c3QKZGlmZmVyIGZyb20gYGN1cnJlbnRgLiBBIG5ldyBwcm9wb3NhbCBvdmVyd3JpdGVzIGFueSBwcmlvciBwZW5kaW5nCnJvdGF0aW9uIGZvciB0aGUgc2FtZSBgY3VycmVudGAgb24gdGhlIHNhbWUgY29sbGVjdGlvbi4AAAAAAAAacHJvcG9zZV9yZWNpcGllbnRfcm90YXRpb24AAAAAAAMAAAAAAAAACmNvbGxlY3Rpb24AAAAAABMAAAAAAAAAB2N1cnJlbnQAAAAAEwAAAAAAAAANbmV3X3JlY2lwaWVudAAAAAAAABMAAAABAAAD6QAAAAIAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAtlRdW90ZSB0aGUgZXhhY3Qgc3BsaXQgYSBzZXR0bGVtZW50IG9mIGBhbW91bnRgIGZvciBgY29sbGVjdGlvbmAKd291bGQgYXBwbHkgKHJlYWQtb25seSB2aWV3KS4KClNldHRsZS1wYXJpdHk6IHRoZSBxdW90ZSBydW5zIHRoZSBzYW1lIHZhbGlkYXRpb24gb3JkZXIgYW5kIHRoZSBzYW1lCnNwbGl0IGRlcml2YXRpb24gYXMgdGhlIHNldHRsZW1lbnQgZW50cnlwb2ludHMg4oCUIGNvbmZpZ3VyYXRpb24gbG9hZAooYE5vdEZvdW5kYCksIGBhbW91bnQgPiAwYCAoYEludmFsaWRJbnB1dGAsIG1pcnJvcmluZwpgZGlzdHJpYnV0ZWAvYHNldHRsZV9zYWxlYCksIHRoZW4gYGVmZmVjdGl2ZV9icHNgICsgYHNwbGl0YCDigJQKc28gdGhlIHJldHVybmVkIG51bWJlcnMgYXJlIHRoZSBzZXR0bGVtZW50J3Mgb3duLCByb3VuZGluZyBpbmNsdWRlZC4KQ2hlY2sgYGdldF9zZXR0bGVtZW50X3Rva2Vuc2Agc2VwYXJhdGVseSBmb3IgdG9rZW4gZWxpZ2liaWxpdHkuIEEKYERpc2FibGVkYCBjb25maWd1cmF0aW9uIHF1b3RlcyBhdCB6ZXJvIGJwcywgbWF0Y2hpbmcgYHNldHRsZV9zYWxlYCdzCnNldHRsZS1pbi1mdWxsIGJlaGF2aW9yLiBObyBzdG9yYWdlIG11dGF0aW9uLCBubyBhdXRob3JpemF0aW9uLCBubwpldmVudHMuIFRoZSByZXR1cm5lZCBgaXNfcGF1c2VkYCBmbGFnIHJlcG9ydHMgd2hldGhlciBzZXR0bGVtZW50IGlzCmN1cnJlbnRseSBibG9ja2VkIGZvciB0aGUgY29sbGVjdGlvbi4AAAAAAAAKcXVvdGVfc2FsZQAAAAAAAgAAAAAAAAAKY29sbGVjdGlvbgAAAAAAEwAAAAAAAAAGYW1vdW50AAAAAAALAAAAAQAAA+kAAAfQAAAACVNhbGVRdW90ZQAAAAAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAnpRdW90ZSBhIGJhdGNoIG9mIHNhbGVzIG9mIGBjb2xsZWN0aW9uYCAocmVhZC1vbmx5IHZpZXcpLgoKU2V0dGxlLXBhcml0eTogdGFrZXMgdGhlIHNhbWUgYHNhbGVzYCBhcmd1bWVudCBhcyBgc2V0dGxlX3NhbGVzYCBhbmQKcnVucyB0aGUgc2FtZSBbYHZhbGlkYXRlX2JhdGNoYF0gYW5kIFtgcGxhbl9iYXRjaGBdIGNvZGUsIHNvIGl0IGZhaWxzCndpdGggdGhlIHNhbWUgZXJyb3JzIOKAlCBgTm90Rm91bmRgLCBgSW52YWxpZElucHV0YCBmb3IgYW4gZW1wdHkgb3IKb3ZlcnNpemVkIGJhdGNoIG9yIGEgbm9uLXBvc2l0aXZlIGFtb3VudCwgYW5kIGBBcml0aG1ldGljT3ZlcmZsb3dgCmZyb20gdGhlIHNwbGl0IG1hdGggb3IgdGhlIGFnZ3JlZ2F0ZSBzdW1tYXJ5IGNoZWNrIOKAlCBhbmQgdGhlIHJldHVybmVkCnBlci1zYWxlIHF1b3RlcyBhbmQgdG90YWxzIGFyZSB0aGUgbnVtYmVycyBgc2V0dGxlX3NhbGVzYCBwYXlzLApyb3VuZGluZyBpbmNsdWRlZC4gQ2hlY2sgYGdldF9zZXR0bGVtZW50X3Rva2Vuc2Agc2VwYXJhdGVseSBmb3IgdG9rZW4KZWxpZ2liaWxpdHkuIE5vIGF1dGhvcml6YXRpb24sIG5vIHRyYW5zZmVycywgbm8gZXZlbnRzLCBhbmQgbm8gc3RvcmFnZQp3cml0ZXMgb3IgVFRMIGV4dGVuc2lvbnMuAAAAAAALcXVvdGVfc2FsZXMAAAAAAgAAAAAAAAAKY29sbGVjdGlvbgAAAAAAEwAAAAAAAAAFc2FsZXMAAAAAAAPqAAAD7QAAAAIAAAATAAAACwAAAAEAAAPpAAAH0AAAAApCYXRjaFF1b3RlAAAAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAAAAAAAUcmVtb3ZlX2V4ZW1wdF9zZWxsZXIAAAACAAAAAAAAAApjb2xsZWN0aW9uAAAAAAATAAAAAAAAAAZzZWxsZXIAAAAAABMAAAABAAAD6QAAAAIAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAALFQYXVzZSBvciB1bnBhdXNlIHNldHRsZW1lbnRzIGZvciBgY29sbGVjdGlvbmAuCgpSZXF1aXJlcyB0aGUgY29sbGVjdGlvbidzIGF1dGhvcml6YXRpb24gYW5kIGFuIGV4aXN0aW5nIHJveWFsdHkKY29uZmlndXJhdGlvbi4gUXVvdGVzIGFuZCBwcmV2aWV3cyByZW1haW4gYXZhaWxhYmxlIHdoaWxlIHBhdXNlZC4AAAAAAAAVc2V0X2NvbGxlY3Rpb25fcGF1c2VkAAAAAAAAAgAAAAAAAAAKY29sbGVjdGlvbgAAAAAAEwAAAAAAAAAGcGF1c2VkAAAAAAABAAAAAQAAA+kAAAACAAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAAAAAAAASc2V0X2V4ZW1wdF9zZWxsZXJzAAAAAAACAAAAAAAAAApjb2xsZWN0aW9uAAAAAAATAAAAAAAAAAdzZWxsZXJzAAAAA+oAAAATAAAAAQAAA+kAAAACAAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAAEdTZXQgb3IgdXBkYXRlIHRoZSBjb2xsZWN0aW9uLXdpZGUgbWF4aW11bSByb3lhbHR5IHJhdGUgaW4gYmFzaXMgcG9pbnRzLgAAAAATc2V0X21heF9yb3lhbHR5X2NhcAAAAAACAAAAAAAAAApjb2xsZWN0aW9uAAAAAAATAAAAAAAAAAdtYXhfYnBzAAAAAAQAAAABAAAD6QAAAAIAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAAAAAAAQc2V0X21pbmltdW1fc2FsZQAAAAIAAAAAAAAACmNvbGxlY3Rpb24AAAAAABMAAAAAAAAAB21pbmltdW0AAAAACwAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAAAAAAAXc2V0X21pbmltdW1fc2FsZV9hbW91bnQAAAAAAgAAAAAAAAAKY29sbGVjdGlvbgAAAAAAEwAAAAAAAAAHbWluaW11bQAAAAALAAAAAQAAA+kAAAACAAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAAitSZWdpc3RlciBvciB1cGRhdGUgYSByb3lhbHR5IGNvbmZpZ3VyYXRpb24gZm9yIGBjb2xsZWN0aW9uYC4KClJlcXVpcmVzIHRoZSBjb2xsZWN0aW9uJ3MgYXV0aG9yaXphdGlvbiBhbmQgYGJwcyA8PSAxMF8wMDBgCigxMDAlKS4gUmUtcmVnaXN0cmF0aW9uIHVwZGF0ZXMgdGhlIGV4aXN0aW5nIGNvbmZpZ3VyYXRpb24gaW4gcGxhY2UuCkFueSBwZW5kaW5nIHJlY2lwaWVudCByb3RhdGlvbiBmb3IgdGhpcyBjb2xsZWN0aW9uIGlzIGNsZWFyZWQuCgpBIHJhdGUgaW5jcmVhc2Ugb3ZlciB0aGUgbGl2ZSByYXRlIHdhaXRzIGZvciB0aGUgY29sbGVjdGlvbidzCmNvbmZpZ3VyZWQgaW5jcmVhc2UgZGVsYXkgKHNlZQpbYE1hcmtldHBsYWNlUm95YWx0aWVzOjpzZXRfcm95YWx0eV9pbmNyZWFzZV9kZWxheWBdKSBhbmQgaXMgcmVjb3JkZWQKYXMgYSBbYFBlbmRpbmdSb3lhbHR5YF0gaW5zdGVhZDsgYSBmaXJzdCByZWdpc3RyYXRpb24sIGEgZGVjcmVhc2UsIG9yCmFuIHVuY2hhbmdlZCByYXRlIGFwcGxpZXMgYXQgb25jZSBhbmQgY2FuY2VscyBhbnkgcGVuZGluZyBpbmNyZWFzZS4AAAAAC3NldF9yb3lhbHR5AAAAAAMAAAAAAAAACmNvbGxlY3Rpb24AAAAAABMAAAAAAAAACXJlY2lwaWVudAAAAAAAABMAAAAAAAAAA2JwcwAAAAAEAAAAAQAAA+kAAAACAAAH0AAAAApGb3JnZUVycm9yAAA=",
        "AAAAAAAAAM5TZXQgb3IgY2xlYXIgdGhlIGNvbGxlY3Rpb24ncyByb3lhbHR5IGV4cGlyeSB0aW1lc3RhbXAuCgpSb3lhbHRpZXMgYXBwbHkgb25seSB3aGlsZSB0aGUgbGVkZ2VyIHRpbWVzdGFtcCBpcyBsZXNzIHRoYW4KYGV4cGlyZXNfYXRgLiBQYXNzaW5nIGBOb25lYCBjbGVhcnMgdGhlIGV4cGlyeS4gUmVxdWlyZXMgdGhlCmNvbGxlY3Rpb24ncyBhdXRob3JpemF0aW9uLgAAAAAAEnNldF9yb3lhbHR5X2V4cGlyeQAAAAAAAgAAAAAAAAAKY29sbGVjdGlvbgAAAAAAEwAAAAAAAAAKZXhwaXJlc19hdAAAAAAD6AAAAAYAAAABAAAD6QAAAAIAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAThTZXQgaG93IG1hbnkgc2Vjb25kcyBhIHJveWFsdHkgaW5jcmVhc2Ugd2FpdHMgYmVmb3JlIGl0IGFwcGxpZXMuCgpSZXF1aXJlcyB0aGUgY29sbGVjdGlvbidzIGF1dGhvcml6YXRpb24gYW5kCmBkZWxheV9zZWNzIDw9IE1BWF9ST1lBTFRZX0lOQ1JFQVNFX0RFTEFZYDsgemVybyAodGhlIGRlZmF1bHQpIGFwcGxpZXMKaW5jcmVhc2VzIGltbWVkaWF0ZWx5LiBPbmx5IGluY3JlYXNlcyBzY2hlZHVsZWQgYWZ0ZXJ3YXJkcyB1c2UgdGhlIG5ldwpkZWxheTsgYW4gaW5jcmVhc2UgYWxyZWFkeSBwZW5kaW5nIGtlZXBzIGl0cyBgZWZmZWN0aXZlX2F0YC4AAAAac2V0X3JveWFsdHlfaW5jcmVhc2VfZGVsYXkAAAAAAAIAAAAAAAAACmNvbGxlY3Rpb24AAAAAABMAAAAAAAAACmRlbGF5X3NlY3MAAAAAAAYAAAABAAAD6QAAAAIAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAIlSZXBsYWNlIGEgY29sbGVjdGlvbidzIHNwbGl0IGF0b21pY2FsbHkuIFplcm8tcmF0ZSByZWNpcGllbnRzIGFyZSB2YWxpZC4KQW55IHBlbmRpbmcgcmVjaXBpZW50IHJvdGF0aW9ucyBmb3IgdGhpcyBjb2xsZWN0aW9uIGFyZSBjbGVhcmVkLgAAAAAAABJzZXRfcm95YWx0eV9zcGxpdHMAAAAAAAIAAAAAAAAACmNvbGxlY3Rpb24AAAAAABMAAAAAAAAACnJlY2lwaWVudHMAAAAAA+oAAAfQAAAADFJveWFsdHlTaGFyZQAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAbNTZXQgb3IgY2xlYXIgcHJpY2UtYnJhY2tldCByb3lhbHR5IHRpZXJzIGAobWluX2Ftb3VudCwgYnBzKWAgZm9yCmBjb2xsZWN0aW9uYC4KClJlcXVpcmVzIHRoZSBjb2xsZWN0aW9uJ3MgYXV0aG9yaXphdGlvbi4gUGFzc2luZyBhbiBlbXB0eSB2ZWN0b3IgY2xlYXJzCmFueSBzdG9yZWQgdGllcnMgYW5kIHJlc3RvcmVzIGZsYXQtcmF0ZSBiZWhhdmlvci4gQSBub24tZW1wdHkgdGFibGUKbXVzdCBzdGFydCBhdCBtaW5pbXVtIHNhbGUgYW1vdW50IGAxYCwgaGF2ZSBzdHJpY3RseSBpbmNyZWFzaW5nIG1pbmltdW0KYW1vdW50cywgaGF2ZSBlYWNoIGBicHMgPD0gMTBfMDAwYCAoYW5kIHdpdGhpbiB0aGUgY29sbGVjdGlvbidzCmNvbmZpZ3VyZWQgbWF4IHJveWFsdHkgY2FwKSwgYW5kIGNvbnRhaW4gYXQgbW9zdCBbYE1BWF9ST1lBTFRZX1RJRVJTYF0KZW50cmllcy4AAAAAEXNldF9yb3lhbHR5X3RpZXJzAAAAAAAAAgAAAAAAAAAKY29sbGVjdGlvbgAAAAAAEwAAAAAAAAAFdGllcnMAAAAAAAPqAAAD7QAAAAIAAAALAAAABAAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAIFSZXBsYWNlIGEgY29sbGVjdGlvbidzIHNldHRsZW1lbnQgdG9rZW4gYWxsb3dsaXN0LiBBbiBlbXB0eSBsaXN0CmNsZWFycyB0aGUgcmVzdHJpY3Rpb24uIFJlcXVpcmVzIHRoZSBjb2xsZWN0aW9uJ3MgYXV0aG9yaXphdGlvbi4AAAAAAAAVc2V0X3NldHRsZW1lbnRfdG9rZW5zAAAAAAAAAgAAAAAAAAAKY29sbGVjdGlvbgAAAAAAEwAAAAAAAAAGdG9rZW5zAAAAAAPqAAAAEwAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAABABTZXR0bGUgYSBzYWxlIG9mIGBjb2xsZWN0aW9uYCBhdG9taWNhbGx5IGluIGB0b2tlbmAuCgpSZXF1aXJlcyB0aGUgY29sbGVjdGlvbidzIGF1dGhvcml6YXRpb24gKGFzIGBkaXN0cmlidXRlYCBkb2VzKQphbmQgdGhlIGBwYXllcmAncywgd2hpY2ggY292ZXJzIGJvdGggbmVzdGVkIHRva2VuIHRyYW5zZmVycy4gUmVxdWlyZXMKYGFtb3VudCA+IDBgIGFuZCBhIHN0b3JlZCBjb25maWd1cmF0aW9uLiBUaGUgc3BsaXQgaXMgY29tcHV0ZWQgd2l0aApjaGVja2VkIGFyaXRobWV0aWMsIGFuZCBib3RoIHRyYW5zZmVycyBydW4gKipiZWZvcmUgYW55IHNldHRsZW1lbnQKc3RhdGUgaXMgY29tbWl0dGVkKio6IHRoZSBzZWxsZXIncyBuZXQgZmlyc3QsIHRoZSByb3lhbHR5IHJlY2lwaWVudApsYXN0LCBzbyBhIGZhaWxlZCB0cmFuc2ZlciBjYW4gbmV2ZXIgbGVhdmUgdGhlIHJveWFsdHkgcmVjaXBpZW50CnBhcnRpYWxseSBwYWlkLiBBIGBEaXNhYmxlZGAgb3IgemVyby1icHMgY29uZmlndXJhdGlvbiBzZXR0bGVzIHRoZQpmdWxsIGFtb3VudCB0byB0aGUgc2VsbGVyIGluIGEgc2luZ2xlIHRyYW5zZmVyLiBUb2tlbiBmYWlsdXJlcyBhcmUKYnVja2V0ZWQgaW50byBbYEZvcmdlRXJyb3I6OlRva2VuVHJhbnNmZXJGYWlsZWRgXSwgYW5kIGFueSByZXR1cm5lZAplcnJvciByb2xscyB0aGUgd2hvbGUgaW52b2NhdGlvbiBiYWNrIOKAlCBpbmNsdWRpbmcgYW4gZWFybGllcgpzdWNjZXNzZnVsIHRyYW5zZmVyIOKAlCBzbyByZXRyeWluZyBhZnRlciBhIGZhaWx1cmUgbmV2ZXIgZG91YmxlLXBheXMuClVzZSBgc2V0dGxlX3NhbGVzYCB0byBzZXR0bGUgYSBiYXRjaCBvZiBzYWxlcyBpbiBvbmUgaW52b2NhdGlvbi4KQSB0b2tlbiBvdXRzaWRlIGEgY29uZmlndXJlZCBzZXR0bGVtZW50IGFsbG93bGlzdCByZXR1cm5zCltgRm9yZ2VFcnJvcjo6SW52YWxpZElucHV0YF0gYmVmb3JlIGFueSB0cmFuc2Zlci4KQSBjb2xsZWN0aW9uIHBhdXNlZCBieSBgc2V0X2NvbGxlY3Rpb25fcGF1c2VkYCBpcyByZWplY3RlZCB3AAAAC3NldHRsZV9zYWxlAAAAAAUAAAAAAAAACmNvbGxlY3Rpb24AAAAAABMAAAAAAAAABXRva2VuAAAAAAAAEwAAAAAAAAAFcGF5ZXIAAAAAAAATAAAAAAAAAAZzZWxsZXIAAAAAABMAAAAAAAAABmFtb3VudAAAAAAACwAAAAEAAAPpAAAH0AAAAApTZXR0bGVtZW50AAAAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAAAAAAAs9TZXR0bGUgYSBiYXRjaCBvZiBzYWxlcyBvZiBgY29sbGVjdGlvbmAgYXRvbWljYWxseSBpbiBgdG9rZW5gLgoKVGhlIGNvbGxlY3Rpb24gYW5kIHBheWVyIGVhY2ggYXV0aG9yaXplIG9uY2UuIFRoZSBwYXllcidzIGF1dGhvcml6YXRpb24KY292ZXJzIGV2ZXJ5IG5lc3RlZCB0b2tlbiB0cmFuc2Zlci4gRWFjaCBzYWxlIHBheXMgaXRzIHNlbGxlciwgZm9sbG93ZWQKYnkgbm9uemVybyByb3lhbHR5IHNoYXJlcyBpbiByZWdpc3RyYXRpb24gb3JkZXIuIER1cGxpY2F0ZSBhZGRyZXNzZXMKcmVjZWl2ZSBlYWNoIGluZGVwZW5kZW50bHkgZmxvb3JlZCBzaGFyZS4KCk1pc3NpbmcgY29uZmlndXJhdGlvbiByZXR1cm5zIGBOb3RGb3VuZGAuIEVtcHR5IG9yIG92ZXJzaXplZCBiYXRjaGVzCmFuZCBub24tcG9zaXRpdmUgYW1vdW50cyByZXR1cm4gYEludmFsaWRJbnB1dGAuIEFsbCBpbnB1dHMgYW5kIHRvdGFscwphcmUgY2hlY2tlZCBiZWZvcmUgdHJhbnNmZXJzLiBBIGZhaWx1cmUgcm9sbHMgYmFjayB0aGUgd2hvbGUgYmF0Y2guCk9uIHN1Y2Nlc3MgdGhlIHN1bW1hcnkgaXMgY29tbWl0dGVkIG9uY2UgYW5kIHNldHRsZW1lbnRzIGFyZSByZXR1cm5lZAppbiBzYWxlIG9yZGVyLiBBIHRva2VuIG91dHNpZGUgYSBjb25maWd1cmVkIHNldHRsZW1lbnQgYWxsb3dsaXN0CnJldHVybnMgW2BGb3JnZUVycm9yOjpJbnZhbGlkSW5wdXRgXSBiZWZvcmUgYW55IHRyYW5zZmVyLgAAAAAMc2V0dGxlX3NhbGVzAAAABAAAAAAAAAAKY29sbGVjdGlvbgAAAAAAEwAAAAAAAAAFdG9rZW4AAAAAAAATAAAAAAAAAAVwYXllcgAAAAAAABMAAAAAAAAABXNhbGVzAAAAAAAD6gAAA+0AAAACAAAAEwAAAAsAAAABAAAD6QAAA+oAAAfQAAAAClNldHRsZW1lbnQAAAAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAAAAAAAPc3RvcmFnZV92ZXJzaW9uAAAAAAAAAAABAAAABA==",
        "AAAAAAAAALFQZXJtaXNzaW9ubGVzcyBrZWVwZXI6IGJ1bXAgdGhlIHJveWFsdHkgYW5kIHN1bW1hcnkgZW50cmllcycgVFRMIHdpdGhvdXQgY2hhbmdpbmcKYW55IHN0YXRlLgoKUmV0dXJucyBgRm9yZ2VFcnJvcjo6Tm90Rm91bmRgIGlmIG5vIHJveWFsdHkgY29uZmlndXJhdGlvbiBleGlzdHMgZm9yIGBjb2xsZWN0aW9uYC4AAAAAAAAJdG91Y2hfdHRsAAAAAAAAAQAAAAAAAAAKY29sbGVjdGlvbgAAAAAAEwAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAAAAAAAHdXBncmFkZQAAAAADAAAAAAAAAAVhZG1pbgAAAAAAABMAAAAAAAAACXdhc21faGFzaAAAAAAAA+4AAAAgAAAAAAAAAA50YXJnZXRfdmVyc2lvbgAAAAAABAAAAAEAAAPpAAAAAgAAB9AAAAAKRm9yZ2VFcnJvcgAA",
        "AAAAAAAAAHFEcnkgcnVuIG9mIFtgU2VsZjo6c2V0X3JveWFsdHlfc3BsaXRzYF06IHRoZSBzYW1lIHZhbGlkYXRpb24sIHdpdGggbm8KYXV0aG9yaXphdGlvbiByZXF1aXJlZCBhbmQgbm90aGluZyB3cml0dGVuLgAAAAAAABd2YWxpZGF0ZV9yb3lhbHR5X3NwbGl0cwAAAAACAAAAAAAAAApjb2xsZWN0aW9uAAAAAAATAAAAAAAAAApyZWNpcGllbnRzAAAAAAPqAAAH0AAAAAxSb3lhbHR5U2hhcmUAAAABAAAD6QAAAAIAAAfQAAAACkZvcmdlRXJyb3IAAA==",
        "AAAABQAAAAAAAAAAAAAAFE1heFJveWFsdHlDYXBDaGFuZ2VkAAAAAQAAABdtYXhfcm95YWx0eV9jYXBfY2hhbmdlZAAAAAADAAAAAAAAAApjb2xsZWN0aW9uAAAAAAATAAAAAQAAAAAAAAAHb2xkX2NhcAAAAAAEAAAAAAAAAAAAAAAHbmV3X2NhcAAAAAAEAAAAAAAAAAI=",
        "AAAABQAAAAAAAAAAAAAAGVJlY2lwaWVudFJvdGF0aW9uQWNjZXB0ZWQAAAAAAAABAAAAG3JlY2lwaWVudF9yb3RhdGlvbl9hY2NlcHRlZAAAAAADAAAAAAAAAApjb2xsZWN0aW9uAAAAAAATAAAAAQAAAAAAAAAIcHJldmlvdXMAAAATAAAAAAAAAAAAAAANbmV3X3JlY2lwaWVudAAAAAAAABMAAAAAAAAAAg==",
        "AAAABQAAAAAAAAAAAAAAGlJlY2lwaWVudFJvdGF0aW9uQ2FuY2VsbGVkAAAAAAABAAAAHHJlY2lwaWVudF9yb3RhdGlvbl9jYW5jZWxsZWQAAAADAAAAAAAAAApjb2xsZWN0aW9uAAAAAAATAAAAAQAAAAAAAAAHY3VycmVudAAAAAATAAAAAAAAAAAAAAANbmV3X3JlY2lwaWVudAAAAAAAABMAAAAAAAAAAg==",
        "AAAABQAAAAAAAAAAAAAAGVJlY2lwaWVudFJvdGF0aW9uUHJvcG9zZWQAAAAAAAABAAAAG3JlY2lwaWVudF9yb3RhdGlvbl9wcm9wb3NlZAAAAAADAAAAAAAAAApjb2xsZWN0aW9uAAAAAAATAAAAAQAAAAAAAAAHY3VycmVudAAAAAATAAAAAAAAAAAAAAANbmV3X3JlY2lwaWVudAAAAAAAABMAAAAAAAAAAg==",
        "AAAABQAAAAAAAAAAAAAAEVJveWFsdHlDb25maWd1cmVkAAAAAAAAAQAAABJyb3lhbHR5X2NvbmZpZ3VyZWQAAAAAAAMAAAAAAAAACmNvbGxlY3Rpb24AAAAAABMAAAABAAAAAAAAAAlyZWNpcGllbnQAAAAAAAATAAAAAAAAAAAAAAADYnBzAAAAAAQAAAAAAAAAAg==",
        "AAAABQAAAAAAAAAAAAAAGFJveWFsdHlJbmNyZWFzZVNjaGVkdWxlZAAAAAEAAAAacm95YWx0eV9pbmNyZWFzZV9zY2hlZHVsZWQAAAAAAAQAAAAAAAAACmNvbGxlY3Rpb24AAAAAABMAAAABAAAAAAAAAAlyZWNpcGllbnQAAAAAAAATAAAAAAAAAAAAAAADYnBzAAAAAAQAAAAAAAAAAAAAAAxlZmZlY3RpdmVfYXQAAAAGAAAAAAAAAAI=",
        "AAAABQAAAAAAAAAAAAAAF1JveWFsdHlTcGxpdHNDb25maWd1cmVkAAAAAAEAAAAZcm95YWx0eV9zcGxpdHNfY29uZmlndXJlZAAAAAAAAAMAAAAAAAAACmNvbGxlY3Rpb24AAAAAABMAAAABAAAAAAAAAApyZWNpcGllbnRzAAAAAAPqAAAH0AAAAAxSb3lhbHR5U2hhcmUAAAAAAAAAAAAAAAl0b3RhbF9icHMAAAAAAAAEAAAAAAAAAAI=",
        "AAAABQAAAAAAAAAAAAAAE1JveWFsdHlUaWVyc0NsZWFyZWQAAAAAAQAAABVyb3lhbHR5X3RpZXJzX2NsZWFyZWQAAAAAAAADAAAAAAAAAApjb2xsZWN0aW9uAAAAAAATAAAAAQAAAAAAAAAJb2xkX3RpZXJzAAAAAAAD6gAAA+0AAAACAAAACwAAAAQAAAAAAAAAAAAAAAluZXdfdGllcnMAAAAAAAPqAAAD7QAAAAIAAAALAAAABAAAAAAAAAAC",
        "AAAABQAAAAAAAAAAAAAAC1NhbGVTZXR0bGVkAAAAAAEAAAAMc2FsZV9zZXR0bGVkAAAACAAAAAAAAAAKY29sbGVjdGlvbgAAAAAAEwAAAAEAAAAAAAAABXRva2VuAAAAAAAAEwAAAAAAAAAAAAAABXBheWVyAAAAAAAAEwAAAAAAAAAAAAAABnNlbGxlcgAAAAAAEwAAAAAAAAAAAAAAEXJveWFsdHlfcmVjaXBpZW50AAAAAAAAEwAAAAAAAAAAAAAADGdyb3NzX2Ftb3VudAAAAAsAAAAAAAAAAAAAAApzZWxsZXJfbmV0AAAAAAALAAAAAAAAAAAAAAANcm95YWx0eV9zaGFyZQAAAAAAAAsAAAAAAAAAAg==",
        "AAAABAAAAZxTaGFyZWQgZXJyb3IgdHlwZSB1c2VkIGFjcm9zcyBhbGwgU29yb2JhbiBGb3JnZSBjb250cmFjdHMuCgpEZWZpbmluZyBhIHNpbmdsZSBlcnJvciBlbnVtIGluIGBzaGFyZWQtdXRpbHNgIGtlZXBzIHRoZSBvbi1jaGFpbiBlcnJvcgpzcGFjZSBjb25zaXN0ZW50IGFuZCBpbnRlbGxpZ2libGUgdG8gU0RLIGNvbnN1bWVycywgYW5kIGF2b2lkcyBldmVyeQpjb250cmFjdCByZS1kZWNsYXJpbmcgdGhlIHNhbWUgZmFpbHVyZSBtb2Rlcy4gQ29udHJhY3QgY3JhdGVzIG1heSBleHBvc2UKdGhlaXIgb3duIGRvbWFpbi1zcGVjaWZpYyBlcnJvcnMsIGJ1dCBzaG91bGQgcHJlZmVyIHRoZXNlIHdoZXJlIHRoZXkgZml0LgoKRXJyb3IgY29kZXMgc3RhcnQgYXQgMTsgY29kZSAwIGlzIHJlc2VydmVkIGJ5IHRoZSBTb3JvYmFuIGhvc3QuAAAAAAAAAApGb3JnZUVycm9yAAAAAAAWAAAAM1RoZSBjYWxsZXIgaXMgbm90IHBlcm1pdHRlZCB0byBwZXJmb3JtIHRoaXMgYWN0aW9uLgAAAAAMVW5hdXRob3JpemVkAAAAAQAAAEpUaGUgcmVxdWVzdGVkIGVudGl0eSAoZXNjcm93LCBwcm9wb3NhbCwgc3Vic2NyaXB0aW9uLCAuLi4pIGRvZXMgbm90IGV4aXN0LgAAAAAACE5vdEZvdW5kAAAAAgAAAEhPbmUgb3IgbW9yZSBhcmd1bWVudHMgZmFpbGVkIHZhbGlkYXRpb24gKGUuZy4gemVybyBhbW91bnQsIGJhZCBhZGRyZXNzKS4AAAAMSW52YWxpZElucHV0AAAAAwAAAENUaGUgY29udHJhY3QgZG9lcyBub3QgaG9sZCBlbm91Z2ggYmFsYW5jZSB0byBzYXRpc2Z5IHRoZSBvcGVyYXRpb24uAAAAABFJbnN1ZmZpY2llbnRGdW5kcwAAAAAAAAQAAABCVGhlIGVudGl0eSB3YXMgYWxyZWFkeSBpbml0aWFsaXNlZDsgcmUtaW5pdGlhbGlzYXRpb24gaXMgcmVqZWN0ZWQuAAAAAAASQWxyZWFkeUluaXRpYWxpemVkAAAAAAAFAAAANlRoZSBlbnRpdHkgd2FzIGV4cGVjdGVkIHRvIGJlIGluaXRpYWxpc2VkIGJ1dCB3YXMgbm90LgAAAAAADk5vdEluaXRpYWxpemVkAAAAAAAGAAAANkFuIG9wZXJhdGlvbiB3YXMgYXR0ZW1wdGVkIGFmdGVyIGl0cyBkZWFkbGluZSBlbGFwc2VkLgAAAAAAD0RlYWRsaW5lUmVhY2hlZAAAAAAHAAAAQUEgcmVxdWlyZWQgdG9rZW4gYWxsb3dhbmNlIHdhcyBsb3dlciB0aGFuIHRoZSBhbW91bnQgYmVpbmcgc3BlbnQuAAAAAAAAFUluc3VmZmljaWVudEFsbG93YW5jZQAAAAAAAAgAAAAjQW4gYXJpdGhtZXRpYyBvcGVyYXRpb24gb3ZlcmZsb3dlZC4AAAAAEkFyaXRobWV0aWNPdmVyZmxvdwAAAAAACQAAAEJDb250cmFjdC1zcGVjaWZpYyBlcnJvciB0aGF0IGRvZXMgbm90IG1hcCB0byB0aGUgY2F0ZWdvcmllcyBhYm92ZS4AAAAAAAZDdXN0b20AAAAAAAoAAAFsQSBTRVAtNDEgdG9rZW4gaW52b2NhdGlvbiBmYWlsZWQgKGluc3VmZmljaWVudCBiYWxhbmNlLCBtaXNzaW5nIG9yCmRlYXV0aG9yaXplZCB0cnVzdGxpbmUsIHVuZGVwbG95ZWQgdG9rZW4gY29udHJhY3QsIG9yIHRva2VuLWxvZ2ljCnJlamVjdGlvbikuIFRoZSByYXcgdG9rZW4gZXJyb3IgZGlzY3JpbWluYW50IGlzIGludGVudGlvbmFsbHkgbm90CmZvcndhcmRlZCDigJQgY2FsbGVycyBjYW5ub3QgdGVsbCB3aGljaCBjb250cmFjdCBwcm9kdWNlZCBhIGZvcndhcmRlZApjb2RlLCBzbyBpdCBpcyBidWNrZXRlZDsgdGhlIHJvb3QgY2F1c2UgcmVtYWlucyB2aXNpYmxlIGluIHRoZQp0cmFuc2FjdGlvbidzIGRpYWdub3N0aWMgZXZlbnRzLgAAABNUb2tlblRyYW5zZmVyRmFpbGVkAAAAAAsAAADbQSBjcm9zcy1jb250cmFjdCBpbnZvY2F0aW9uIGZhaWxlZCAodGFyZ2V0IHJldmVydGVkIG9yIGhvc3QKYWJvcnQpLiBUaGUgdGFyZ2V0IHJldmVydHMgYXJlIHN1cmZhY2VkIGhlcmUgc28gdGhlIGNhbGxlciBjYW4KZGlzdGluZ3Vpc2ggdGhlbSBmcm9tIHRva2VuLXRyYW5zZmVyIGZhaWx1cmVzLCBhbmQgdGhlIGludm9raW5nCnRyYW5zYWN0aW9uIGlzIGxlZnQgdW4tZXhlY3V0ZWQuAAAAABhDb250cmFjdEludm9jYXRpb25GYWlsZWQAAAAMAAABDFRoZSByZXF1ZXN0ZWQgd2l0aGRyYXdhbCB3b3VsZCBwdXNoIGEgdG9rZW4ncyByb2xsaW5nLXdpbmRvdyB0b3RhbApwYXN0IGl0cyBjb25maWd1cmVkIHdpdGhkcmF3YWwgbGltaXQuIEtlcHQgZGlzdGluY3QgZnJvbQpbYEZvcmdlRXJyb3I6OkludmFsaWRJbnB1dGBdIHNvIGEgY2FsbGVyIGNhbiB0ZWxsIGEgcG9saWN5IHJlamVjdGlvbgooYSB2YWxpZCB3aXRoZHJhd2FsIHRoYXQgaXMgdG9vIGxhcmdlIHJpZ2h0IG5vdykgZnJvbSBhIG1hbGZvcm1lZAphcmd1bWVudC4AAAAXV2l0aGRyYXdhbExpbWl0RXhjZWVkZWQAAAAADQAAARtBIHN1YnNjcmlwdGlvbiBpcyBpbiB0aGUgYFBhc3REdWVgIGxhcHNlZCBzdGF0ZSBhbmQgdGhlIHJlcXVlc3RlZApvcGVyYXRpb24gY2Fubm90IGJlIHBlcmZvcm1lZCB1bnRpbCBhIGNhdGNoLXVwIGNoYXJnZSByZXN0b3JlcyBpdCB0bwpgQWN0aXZlYC4gS2VwdCBkaXN0aW5jdCBmcm9tIFtgRm9yZ2VFcnJvcjo6RGVhZGxpbmVSZWFjaGVkYF0gc28gYSBjYWxsZXIKY2FuIHRlbGwgYSBsYXBzZWQgYmlsbGluZyBzdGF0ZSBmcm9tIGFuIGFyZ3VtZW50IHRoYXQgd2FzIG1lcmVseQp0b28gZWFybHkuAAAAABNTdWJzY3JpcHRpb25QYXN0RHVlAAAAAA4AAABxQSBwcm9wb3NlciBoYXMgcmVhY2hlZCB0aGUgbWF4aW11bSBhbGxvd2VkIGNvbmN1cnJlbnQgYWN0aXZlIHByb3Bvc2FscwpvciBpcyB3aXRoaW4gdGhlIHByb3Bvc2VyIGNvb2xkb3duIHdpbmRvdy4AAAAAAAAQUHJvcG9zZXJDb29sZG93bgAAAA8AAAEvQSBzZWxsZXIncyByZWxlYXNlIHJlcXVlc3QgaXMgd2FpdGluZyBvdXQgaXRzIHJldmlldyB3aW5kb3csIHNvIHRoZQpidXllciBjYW5ub3QgdGFrZSB0aGUgZnVuZHMgYmFjayBieSByZWZ1bmRpbmcuIFRoZSBidXllciBjYW4gYXBwcm92ZQp0aGUgcmVsZWFzZSBvciByYWlzZSBhIGRpc3B1dGUgaW5zdGVhZC4gS2VwdCBkaXN0aW5jdCBmcm9tCltgRm9yZ2VFcnJvcjo6SW52YWxpZElucHV0YF0gc28gYSB3YWxsZXQgY2FuIGV4cGxhaW4gd2h5IHRoZSByZWZ1bmQKd2FzIHJlZnVzZWQgYW5kIG9mZmVyIHRoZSBkaXNwdXRlIHBhdGguAAAAAA5SZWxlYXNlUGVuZGluZwAAAAAAEAAAADlUaGUgY3VycmVudCBsaWZlY3ljbGUgc3RhdGUgZG9lcyBub3QgYWxsb3cgdGhlIG9wZXJhdGlvbi4AAAAAAAAMSW52YWxpZFN0YXRlAAAAEQAAAK5BIHRyYW5jaGUgaW5kZXggcGFzc2VkIHRvIGEgcGVyLXRyYW5jaGUgdmVzdGluZyBvcGVyYXRpb24gaXMgb3V0c2lkZQp0aGUgc2NoZWR1bGUncyB0cmFuY2hlIHRhYmxlOyBpbnNwZWN0IHRoZSByZWNvcmRlZCB0cmFuY2hlIGNvdW50IGFuZApyZXRyeSB3aXRoIGEgdmFsaWQgemVyby1iYXNlZCBpbmRleC4AAAAAABZUcmFuY2hlSW5kZXhPdXRPZlJhbmdlAAAAAAASAAAAvlRoZSBzZWxlY3RlZCBhcmJpdGVyIGlzIG5vdCBpbiB0aGUgZXh0ZXJuYWwgYXJiaXRlciByZWdpc3RyeSAobmV2ZXIKcmVnaXN0ZXJlZCwgb3Igc2luY2UgcmVtb3ZlZCkuIEtlcHQgZGlzdGluY3QgZnJvbQpbYEZvcmdlRXJyb3I6Ok5vdEZvdW5kYF0gc28gYSB3YWxsZXQgY2FuIHByb21wdCBmb3IgYSBkaWZmZXJlbnQgYXJiaXRlci4AAAAAABRBcmJpdGVyTm90UmVnaXN0ZXJlZAAAABMAAABAVGhlIGFyYml0ZXIgaXMgYWxyZWFkeSBwcmVzZW50IGluIHRoZSBleHRlcm5hbCBhcmJpdGVyIHJlZ2lzdHJ5LgAAABhBcmJpdGVyQWxyZWFkeVJlZ2lzdGVyZWQAAAAUAAAATEEgcHJvcG9zZXIgZG9lcyBub3QgaGF2ZSBlbm91Z2ggZWZmZWN0aXZlIHZvdGluZyBwb3dlciB0byBjcmVhdGUgYSBwcm9wb3NhbC4AAAAZSW5zdWZmaWNpZW50UHJvcG9zZXJQb3dlcgAAAAAAABUAAABJQSBzdWNjZWVkZWQgcHJvcG9zYWwgd2FzIG5vdCBleGVjdXRlZCB3aXRoaW4gaXRzIGNvbmZpZ3VyZWQgZ3JhY2UgcGVyaW9kLgAAAAAAAA9Qcm9wb3NhbEV4cGlyZWQAAAAAFg==" ]),
      options
    )
  }
  public readonly fromJSON = {
    migrate: this.txFromJSON<Result<void>>,
        upgrade: this.txFromJSON<Result<void>>,
        touch_ttl: this.txFromJSON<Result<void>>,
        distribute: this.txFromJSON<Result<i128>>,
        quote_sale: this.txFromJSON<Result<SaleQuote>>,
        get_royalty: this.txFromJSON<Result<Royalty>>,
        quote_sales: this.txFromJSON<Result<BatchQuote>>,
        set_royalty: this.txFromJSON<Result<void>>,
        settle_sale: this.txFromJSON<Result<Settlement>>,
        settle_sales: this.txFromJSON<Result<Array<Settlement>>>,
        cancel_upgrade: this.txFromJSON<Result<void>>,
        pending_upgrade: this.txFromJSON<Option<u32>>,
        storage_version: this.txFromJSON<u32>,
        get_minimum_sale: this.txFromJSON<i128>,
        is_exempt_seller: this.txFromJSON<boolean>,
        set_minimum_sale: this.txFromJSON<Result<void>>,
        add_exempt_seller: this.txFromJSON<Result<void>>,
        get_royalty_tiers: this.txFromJSON<Array<readonly [i128, u32]>>,
        set_royalty_tiers: this.txFromJSON<Result<void>>,
        get_exempt_sellers: this.txFromJSON<Array<string>>,
        get_royalty_expiry: this.txFromJSON<Option<u64>>,
        get_royalty_splits: this.txFromJSON<Result<Array<RoyaltyShare>>>,
        preview_settlement: this.txFromJSON<Result<SettlementPreview>>,
        set_exempt_sellers: this.txFromJSON<Result<void>>,
        set_royalty_expiry: this.txFromJSON<Result<void>>,
        set_royalty_splits: this.txFromJSON<Result<void>>,
        clear_royalty_tiers: this.txFromJSON<Result<void>>,
        get_max_royalty_cap: this.txFromJSON<u32>,
        get_pending_royalty: this.txFromJSON<Option<PendingRoyalty>>,
        set_max_royalty_cap: this.txFromJSON<Result<void>>,
        get_pending_rotation: this.txFromJSON<Option<string>>,
        is_collection_paused: this.txFromJSON<boolean>,
        remove_exempt_seller: this.txFromJSON<Result<void>>,
        get_collection_config: this.txFromJSON<Result<CollectionConfig>>,
        get_settlement_tokens: this.txFromJSON<Array<string>>,
        set_collection_paused: this.txFromJSON<Result<void>>,
        set_settlement_tokens: this.txFromJSON<Result<void>>,
        get_recipient_earnings: this.txFromJSON<i128>,
        get_settlement_summary: this.txFromJSON<Result<SettlementSummary>>,
        get_minimum_sale_amount: this.txFromJSON<i128>,
        set_minimum_sale_amount: this.txFromJSON<Result<void>>,
        validate_royalty_splits: this.txFromJSON<Result<void>>,
        accept_recipient_rotation: this.txFromJSON<Result<void>>,
        cancel_recipient_rotation: this.txFromJSON<Result<void>>,
        get_recipient_collections: this.txFromJSON<Result<Array<string>>>,
        get_configured_collections: this.txFromJSON<Result<CollectionPage>>,
        get_max_royalty_recipients: this.txFromJSON<u32>,
        get_royalty_increase_delay: this.txFromJSON<u64>,
        propose_recipient_rotation: this.txFromJSON<Result<void>>,
        set_royalty_increase_delay: this.txFromJSON<Result<void>>,
        get_collections_for_recipient: this.txFromJSON<Result<Array<string>>>,
        get_settlement_summary_for_token: this.txFromJSON<Result<TokenSettlementSummary>>
  }
}