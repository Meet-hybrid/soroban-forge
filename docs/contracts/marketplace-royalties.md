# Marketplace Royalties Contract

NFT / digital asset sales with configurable royalty distribution across
secondary sales — distributed by `distribute` (real SEP-41 royalty payout)
and settled atomically in real SEP-41 tokens by `settle_sale` (one sale) or
`settle_sales` (a capped, all-or-nothing batch).

Integrating a marketplace? See the
[Integration Guide](./marketplace-royalties-integration.md).

## Interface

```rust
fn set_royalty(collection, recipient, bps) -> Result<(), ForgeError>
fn set_royalty_splits(collection, recipients: Vec<RoyaltyShare>) -> Result<(), ForgeError>
fn validate_royalty_splits(collection, recipients: Vec<RoyaltyShare>) -> Result<(), ForgeError> // dry run, writes nothing
fn set_max_royalty_cap(collection, max_bps) -> Result<(), ForgeError>
fn get_max_royalty_cap(collection) -> u32
fn get_max_royalty_recipients() -> u32
fn set_settlement_tokens(collection, tokens: Vec<Address>) -> Result<(), ForgeError>
fn get_settlement_tokens(collection) -> Vec<Address>
fn set_royalty_increase_delay(collection, delay_secs: u64) -> Result<(), ForgeError>
fn get_royalty_increase_delay(collection) -> u64
fn get_pending_royalty(collection) -> Option<PendingRoyalty>
fn set_royalty_tiers(collection, tiers: Vec<(i128, u32)>) -> Result<(), ForgeError>
fn clear_royalty_tiers(collection) -> Result<(), ForgeError>
fn get_royalty_tiers(collection) -> Vec<(i128, u32)>
fn disable_royalty(collection) -> Result<(), ForgeError>
fn enable_royalty(collection) -> Result<(), ForgeError>
fn distribute(collection, token, payer, seller, amount) -> Result<i128, ForgeError>
fn settle_sale(collection, token, payer, seller, amount) -> Result<Settlement, ForgeError>
fn settle_sales(collection, token, payer, sales: Vec<(seller, amount)>) -> Result<Vec<Settlement>, ForgeError>
fn get_collection_config(collection) -> Result<CollectionConfig, ForgeError>
fn get_royalty(collection) -> Result<Royalty, ForgeError>
fn get_royalty_splits(collection) -> Result<Vec<RoyaltyShare>, ForgeError>
fn get_settlement_summary(collection) -> Result<SettlementSummary, ForgeError>
fn get_settlement_summary_for_token(collection, token) -> Result<TokenSettlementSummary, ForgeError>
fn get_recipient_earnings(recipient, token) -> i128
fn get_configured_collections(cursor, limit) -> Result<CollectionPage, ForgeError>
fn quote_sale(collection, amount) -> Result<SaleQuote, ForgeError>
fn quote_sales(collection, sales: Vec<(seller, amount)>) -> Result<BatchQuote, ForgeError>
fn preview_settlement(collection, amount) -> Result<SettlementPreview, ForgeError>
fn touch_ttl(collection) -> Result<(), ForgeError>

// Recipient rotation
fn propose_recipient_rotation(collection, current, new_recipient) -> Result<(), ForgeError>
fn accept_recipient_rotation(collection, current) -> Result<(), ForgeError>
fn cancel_recipient_rotation(collection, current) -> Result<(), ForgeError>
fn get_pending_rotation(collection, current) -> Option<Address>
```

## Listing configured collections

A collection is added to an index the first time `set_royalty` or
`set_royalty_splits` succeeds for it. Call
`get_configured_collections(cursor, limit)` with `cursor` 0, then pass back
`next_cursor` until it is `None`. `limit` must be between 1 and
`MAX_COLLECTION_PAGE_SIZE` (20). Collections configured before the index
existed appear once they are configured again.

## Royalty increase delay

A collection could raise its royalty just before a large sale. To prevent
that, a rate **increase** waits for a configurable delay while a **decrease**
applies at once.

- `set_royalty_increase_delay(collection, delay_secs)` requires the
  collection's authorization and `delay_secs <= MAX_ROYALTY_INCREASE_DELAY`
  (30 days). The default is `0`, which applies increases immediately.
- `set_royalty` / `set_royalty_splits` with a total rate above the live rate
  record a `PendingRoyalty { recipients, bps, effective_at }` with
  `effective_at = now + delay` and emit `RoyaltyIncreaseScheduled`. The live
  rate is unchanged until then.
- A first registration, a decrease, or an unchanged rate applies at once and
  cancels any pending increase. A new increase replaces a pending one and
  restarts the delay.
- `get_pending_royalty(collection)` is a read-only query for the pending rate
  and when it applies. It returns `None` when nothing is pending, including
  once `effective_at` has passed.
- A sale settled at ledger time `effective_at` or later uses the new rate; a
  sale one second earlier uses the old rate. `settle_sale`, `settle_sales`,
  `distribute`, `quote_sale`, `preview_settlement`, `get_royalty` and
  `get_royalty_splits` all agree at a given timestamp.
- `set_max_royalty_cap` rejects a cap below a pending increase, and accepting
  a recipient rotation also updates a pending increase.

Known limits: `set_royalty_tiers` is not delayed, and lowering the delay
affects only increases scheduled afterwards.

## Concepts

- **Creators** receive a split of every sale, paid to the configured
  `recipient` on settlement.
- **Sellers** receive the net of every sale.
- **Payers** fund both transfers from their `token` balance in a single
  authorized call.

## Settlement

`settle_sale` moves one sale's proceeds with escrow's transfer-before-state
ordering:

1. Load the collection's configuration (`NotFound` if unregistered), validate
   `amount > 0` (`InvalidInput`), and require the collection's and the payer's
   authorization.
2. Compute `royalty_share = amount * bps / 10_000` (floored) and
   `seller_net = amount - royalty_share` with checked arithmetic
   (`ArithmeticOverflow`), and stage the updated settlement totals. The two
   parts always sum exactly to `amount` — rounding dust stays with the
   seller.
3. Transfer `seller_net` from `payer` to `seller`, then `royalty_share` from
   `payer` to the configured `recipient` — the recipient is paid last.
4. Only after both transfers succeed, commit the collection's cumulative
   settlement totals and return the `Settlement`.

`get_settlement_summary` keeps reporting the collection-wide aggregate across
all tokens. `get_settlement_summary_for_token(collection, token)` reports the
same totals for one token: number of sales, gross volume, and royalties paid.
Both `distribute` and the `settle_sale`/`settle_sales` batch path update the
per-token record, so its totals equal the sum of the settlement entries made
in that token, including every sale in a batch. It is a read-only view and
returns `NotFound` until the first successful settlement in that token.

A `Disabled` or zero-bps configuration skips the recipient transfer and
settles the full amount to the seller. Token failures (insufficient balance,
missing trustline, undeployed token) surface as
`ForgeError::TokenTransferFailed`, and any returned error rolls back the
whole invocation — a failed settlement can never leave the recipient
partially paid and never commits totals.

`distribute` is a standalone royalty settlement: it transfers the royalty
share of `amount` (`amount * bps / 10_000`, floored) from `payer` to the
configured recipient in `token`, records the settlement totals, and returns
the seller's net after royalties — the seller is **not** paid here. It is
for callers that handle the underlying sale/payment outside `settle_sale`
and only need the royalty leg settled; a `Disabled` or zero-bps
configuration transfers nothing and returns the full `amount`. It requires
the collection's and the payer's authorization, and emits the same
`SaleSettled` event as the settlement entrypoints.

### Settlement tokens and split limits

A collection may call `set_settlement_tokens(collection, tokens)` with its
own authorization to restrict the SEP-41 payment tokens used for
`distribute`, `settle_sale` and `settle_sales`. Passing an empty vector clears
the restriction. `get_settlement_tokens` is read-only; collections without a
stored allowlist accept any token. Settlement in a disallowed token returns
`ForgeError::InvalidInput` before transfers or accounting changes. Quotes
and previews describe token-independent split amounts; check the allowlist
for token eligibility. Settlement and `touch_ttl` keep a stored list alive.

`get_max_royalty_recipients()` returns the contract-wide maximum of five
recipients per split. Longer splits return `ForgeError::InvalidInput` from
both `validate_royalty_splits` and `set_royalty_splits`. Each nonzero share
requires a nested token transfer and an earnings update. A split at the cap
therefore permits up to six transfers per sale (seller plus five recipients)
and at most 120 across a 20-sale batch, bounding instruction, ledger access,
authorization and event costs. Use smaller batches when those costs approach
the network resource limits.

### Price-bracket royalty tiers

Collections can configure sale-size brackets via `set_royalty_tiers(collection, tiers)` where each entry is `(min_amount, bps)`:

- **Authorization**: requires `collection.require_auth()`.
- **Validation**: non-empty tier tables must start at `min_amount == 1`, be strictly increasing in `min_amount` (unsorted or duplicate minimums return `ForgeError::InvalidInput`), keep every `bps <= 10_000` and within the collection's configured `max_royalty_cap`, and contain at most `MAX_ROYALTY_TIERS` (`16`) entries. The 16-tier cap bounds persistent storage size and per-sale scan cost across `MAX_SETTLE_SALES` (20-sale) batches while covering typical multi-bracket schedules.
- **Bracket resolution**: `settle_sale`, `settle_sales`, `distribute`, `quote_sale`, and `preview_settlement` select the `bps` of the highest tier whose `min_amount <= amount` (so each sale in a `settle_sales` batch resolves its own bracket independently).
- **Multi-recipient split application**: once the active tier rate `tier_bps` is selected, each registered recipient receives `floor(amount * tier_bps * recipient_bps / (10_000 * total_configured_bps))` using overflow-safe quotient/remainder arithmetic (or equal shares across configured recipients if all configured weights are zero). Each share is floored independently and any rounding dust stays with the seller, preserving `sum(recipient_shares) + seller_net == amount` exactly at every bracket edge (`min - 1`, `min`, `min + 1`) and up to `i128::MAX`. `Disabled` collections continue settling in full to the seller at 0 bps.
- **Unchanged default**: collections without tiers behave identically to flat-rate settlement.
- **Query and clearing**: `get_royalty_tiers(collection)` is a pure read-only view returning the stored `Vec<(i128, u32)>` (or an empty vector when unset) with no authorization, events, storage writes, or TTL bumps. Clearing tiers is supported via either `set_royalty_tiers(collection, vec![])` or `clear_royalty_tiers(collection)` (both require `collection` authorization) and immediately restores flat-rate behavior.

### Pausing a collection

`set_collection_paused(collection, paused)` stops or resumes settlement for one
collection. It requires the collection's authorization and an existing royalty
configuration (`NotFound` otherwise). While paused, `distribute`, `settle_sale`
and `settle_sales` return `InvalidState` before any transfer. Quotes and
previews keep working and report the pause in `is_paused`, and
`is_collection_paused(collection)` reads it directly.

### Sale quotes

`quote_sale(collection, amount)` is a read-only view returning the exact
split a settlement of `amount` would apply, as a `SaleQuote { gross,
royalty_bps, royalty_amount, seller_net, is_paused }`. Settle-parity guarantee: the
quote runs the same validation order and the same derivation as the
settlement entrypoints — configuration load (`NotFound` for an unregistered
collection), `amount > 0` (`InvalidInput`, mirroring `distribute` and
`settle_sale`), then the same `effective_bps` + `split` resolution — so the
returned numbers are the settlement's own, floor rounding included, and
`royalty_amount + seller_net == gross` exactly. A `Disabled` configuration
quotes at zero bps, matching `settle_sale`'s settle-in-full behavior. The
quote never mutates storage, requires no authorization, and emits no events.

### Batch quotes

`quote_sales(collection, sales)` is the read-only counterpart of
`settle_sales`: it takes the same `sales` argument (up to `MAX_SETTLE_SALES`
(20) `(seller, amount)` pairs) and returns a `BatchQuote { quotes, gross_total,
royalty_total, seller_total, is_paused }` — one `SaleQuote` per sale in order, plus the
batch totals, with `royalty_total + seller_total == gross_total` exactly. It
runs the same `validate_batch` and `plan_batch` code as `settle_sales`, so it
fails with the same errors (`NotFound` for an unregistered collection,
`InvalidInput` for an empty or oversized batch or a non-positive amount,
`ArithmeticOverflow` from the split math or the aggregate check against the
stored summary) and returns exactly what the settlement pays, floor rounding
included. It never moves tokens, writes storage, requires authorization,
emits events, or extends a TTL. The seller addresses do not affect the
quote; they are accepted so a marketplace can pass the same `sales` array to
`quote_sales` and then to `settle_sales`.

### Batch settlement

`settle_sales` settles a batch of sales of one collection in one invocation
against one payer authorization, with per-sale semantics identical to
`settle_sale`:

1. Load the configuration (`NotFound` if unregistered), then validate the
   whole batch before any token moves: `sales` must be non-empty and at
   most `MAX_SETTLE_SALES` (20) long, and every `amount` must be positive
   (`InvalidInput` for either).
2. Require the collection's and the payer's authorization once — the
   payer's single `require_auth` covers every nested token transfer in the
   batch.
3. Compute each sale's split and the batch aggregate with checked
   arithmetic, then stage the updated settlement totals.
4. Transfer each sale in order, seller first and royalty recipient last,
   skipping the recipient transfer when the share floors to zero.
5. Only after every transfer succeeds, commit the summary once with the
   batch's aggregate deltas and return the per-sale `Settlement`s in sale
   order.

Atomicity is all-or-nothing for the batch: a failure in any sale rolls the
whole invocation back.

## Recipient Rotation

A royalty recipient can propose to transfer their payout address to a new
address without changing the royalty rate or split ordering. The new address
must explicitly accept the rotation before it takes effect.

### Rotation lifecycle

```
propose_recipient_rotation(collection, current, new_recipient)
  └─ requires: current.require_auth()
  └─ stored as PendingRotation(collection, current) = new_recipient

accept_recipient_rotation(collection, current)
  └─ requires: new_recipient.require_auth()   (loaded from pending record)
  └─ replaces current → new_recipient in every split entry
  └─ removes the pending record

cancel_recipient_rotation(collection, current)
  └─ requires: current.require_auth()
  └─ removes the pending record

get_pending_rotation(collection, current) -> Option<Address>
  └─ no authorization required
```

### Authorization requirements

| Entrypoint                      | Required auth        |
|---------------------------------|----------------------|
| `propose_recipient_rotation`    | `current`            |
| `accept_recipient_rotation`     | proposed `new_recipient` (resolved from storage) |
| `cancel_recipient_rotation`     | `current`            |
| `get_pending_rotation`          | none (read-only)     |

### Settlement behaviour

**Before acceptance:** `settle_sale` and `settle_sales` continue paying the
existing `current` recipient. A pending rotation has zero effect on
settlement.

**After acceptance:** all subsequent settlements pay `new_recipient` at the
same basis points. The total payout for any given gross amount is unchanged —
only the destination address changes.

**Reconfiguration:** calling `set_royalty` or `set_royalty_splits` on a
collection immediately clears all pending rotations for every previously
configured recipient. The collection contract's reconfiguration authority
supersedes any in-flight rotation.

### Error conditions

| Error              | Trigger                                                        |
|--------------------|----------------------------------------------------------------|
| `NotFound`         | Collection not configured in `propose_recipient_rotation`     |
| `NotFound`         | `current` is not an existing recipient in `propose_recipient_rotation` |
| `NotFound`         | No pending rotation in `accept_recipient_rotation` or `cancel_recipient_rotation` |
| `NotFound`         | Collection not configured in `accept_recipient_rotation` (after rotation cleared by reconfiguration) |
| `InvalidInput`     | `new_recipient == current` in `propose_recipient_rotation`    |
| `InvalidInput`     | Proposed `new_recipient` is already a configured recipient in `accept_recipient_rotation` |

### Invariants

- Rotation never changes `bps` values or recipient ordering.
- Rotation never creates or destroys royalty value — the gross payout for
  any sale amount is identical before and after rotation.
- Multiple split entries belonging to the same recipient are all updated.
- A pending rotation is a point-in-time intent — it does not affect any
  settlement until accepted.
- No intermediate state is observable where some split entries have been
  updated but others have not: acceptance is atomic.

## Compatibility

`set_royalty` and `get_royalty` are unchanged. `distribute` now takes the
full settlement context `(collection, token, payer, seller, amount)` — the
same parameter order as `settle_sale` — and pays the royalty share instead
of computing it. `settle_sale`, `settle_sales`, and
`get_settlement_summary`, `get_settlement_summary_for_token`, and
per-token settlement records are additive; the generated
`SorobanForgeMarketplaceRoyaltiesClient` gains all entrypoints automatically,
and `Settlement`/`SettlementSummary` are shared by both settlement
entrypoints.

## Storage & TTL Maintenance

Persistent storage keys:
- `Royalty(Address)` — royalty configuration record.
- `Summary(Address)` — cumulative settlement totals.
- `Splits(Address)` — multi-recipient split vector.
- `PendingRotation(Address, Address)` — `(collection, current_recipient)` → `new_recipient`.

`set_royalty`, `distribute`, `settle_sale`, and `settle_sales` extend
persistent storage TTL on every write to a 30-day horizon.

A permissionless public keeper entrypoint `touch_ttl(collection)` allows
anyone to bump persistent storage TTL for a collection's `Royalty` and
`Summary` records.

`distribute`, `settle_sale`, and `settle_sales` also extend the `MaxCap` and
`Tiers` entries when they are stored, so a collection that keeps settling
sales keeps its whole configuration alive. A `PendingRotation` is the one
exception: it is written once, by `propose_recipient_rotation`, and stays
valid for 30 days from that proposal. Settlement and `touch_ttl` do not
extend it, and proposing the rotation again renews it.

## Events

- `RoyaltyConfigured` (topic: `collection`) — emitted on `set_royalty` / `set_royalty_splits`. Contains `recipient` and `bps` (for multi-recipient splits, the first recipient and total `bps`).
- `RoyaltySplitsConfigured` (topic: `collection`) — emitted on `set_royalty_splits`. Contains the full ordered `recipients: Vec<RoyaltyShare>` list and `total_bps`.
- `MaxRoyaltyCapChanged` (topic: `collection`) — emitted on `set_max_royalty_cap`. Contains `old_cap` and `new_cap` in basis points.
- `RoyaltyTiersCleared` (topic: `collection`) — emitted on `clear_royalty_tiers` or `set_royalty_tiers` with an empty list. Contains the cleared `old_tiers` and the empty `new_tiers`.
- `SaleSettled` (topic: `collection`) — emitted on `settle_sale` / `settle_sales` / `distribute`. Contains `token`, `payer`, `seller`, `royalty_recipient`, `gross_amount`, `seller_net`, `royalty_share`.
- `RecipientRotationProposed` (topic: `collection`) — emitted on `propose_recipient_rotation`. Contains `current` and `new_recipient`.
- `RecipientRotationAccepted` (topic: `collection`) — emitted on `accept_recipient_rotation`. Contains `previous` and `new_recipient`.
- `RecipientRotationCancelled` (topic: `collection`) — emitted on `cancel_recipient_rotation`. Contains `current` and `new_recipient`.

## Concepts

- **Creators** receive a split of every sale, paid to the configured
  `recipient` on settlement.
- **Sellers** receive the net of every sale.
- **Payers** fund both transfers from their `token` balance in a single
  authorized call.

## Settlement

`settle_sale` moves one sale's proceeds with escrow's transfer-before-state
ordering:

1. Load the collection's configuration (`NotFound` if unregistered), validate
   `amount > 0` (`InvalidInput`), and require the collection's and the payer's
   authorization.
2. Compute `royalty_share = amount * bps / 10_000` (floored) and
   `seller_net = amount - royalty_share` with checked arithmetic
   (`ArithmeticOverflow`), and stage the updated settlement totals. The two
   parts always sum exactly to `amount` — rounding dust stays with the
   seller.
3. Transfer `seller_net` from `payer` to `seller`, then `royalty_share` from
   `payer` to the configured `recipient` — the recipient is paid last.
4. Only after both transfers succeed, commit the collection's cumulative
   settlement totals and return the `Settlement`.

`get_settlement_summary` keeps reporting the collection-wide aggregate across
all tokens. `get_settlement_summary_for_token(collection, token)` reports the
same totals for one token: number of sales, gross volume, and royalties paid.
Both `distribute` and the `settle_sale`/`settle_sales` batch path update the
per-token record, so its totals equal the sum of the settlement entries made
in that token, including every sale in a batch. It is a read-only view and
returns `NotFound` until the first successful settlement in that token.

A `Disabled` or zero-bps configuration skips the recipient transfer and
settles the full amount to the seller. Token failures (insufficient balance,
missing trustline, undeployed token) surface as
`ForgeError::TokenTransferFailed`, and any returned error rolls back the
whole invocation — a failed settlement can never leave the recipient
partially paid and never commits totals.

`distribute` is a standalone royalty settlement: it transfers the royalty
share of `amount` (`amount * bps / 10_000`, floored) from `payer` to the
configured recipient in `token`, records the settlement totals, and returns
the seller's net after royalties — the seller is **not** paid here. It is
for callers that handle the underlying sale/payment outside `settle_sale`
and only need the royalty leg settled; a `Disabled` or zero-bps
configuration transfers nothing and returns the full `amount`. It requires
the collection's and the payer's authorization, and emits the same
`SaleSettled` event as the settlement entrypoints.

### Sale quotes

`quote_sale(collection, amount)` is a read-only view returning the exact
split a settlement of `amount` would apply, as a `SaleQuote { gross,
royalty_bps, royalty_amount, seller_net, is_paused }`. Settle-parity guarantee: the
quote runs the same validation order and the same derivation as the
settlement entrypoints — configuration load (`NotFound` for an unregistered
collection), `amount > 0` (`InvalidInput`, mirroring `distribute` and
`settle_sale`), then the same `effective_bps` + `split` resolution — so the
returned numbers are the settlement's own, floor rounding included, and
`royalty_amount + seller_net == gross` exactly. A `Disabled` configuration
quotes at zero bps, matching `settle_sale`'s settle-in-full behavior. The
quote never mutates storage, requires no authorization, and emits no events.
It is the per-sale counterpart of `get_settlement_summary` and exists so a
marketplace UI can display "you will pay X, royalty is Y, seller receives
Z" from the contract's own math instead of a parallel off-chain
implementation.

### Settlement preview

`preview_settlement(collection, amount)` returns `gross`, `recipients`
(ordered address/amount pairs, including zero payments), `royalty_amount`,
`seller_net`, and `rounding_residue`. The recipient amounts sum to
`royalty_amount`, and that total plus `seller_net` equals `gross`.

The residue is the royalty floored once at the effective aggregate rate
minus the sum of the independently floored recipient amounts. It is already
included in seller proceeds. For example, two 3,333 bps entries on a sale of
101 each receive 33. The seller receives 35, including 1 unit of split
rounding residue. Disabled and zero-rate configurations pay no royalties.
Legacy single-recipient configurations return one entry.

This query reads the registered recipient list, which is validated when set.
It requires no authorization and does not change balances, events, storage,
or TTL. An unregistered collection returns `NotFound` and a non-positive
amount returns `InvalidInput`.

### Batch settlement

`settle_sales` settles a batch of sales of one collection in one invocation
against one payer authorization, with per-sale semantics identical to
`settle_sale`:

1. Load the configuration (`NotFound` if unregistered), then validate the
   whole batch before any token moves: `sales` must be non-empty and at
   most `MAX_SETTLE_SALES` (20) long, and every `amount` must be positive
   (`InvalidInput` for either). The cap bounds one transaction's worst case
   to at most `(1 + MAX_ROYALTY_RECIPIENTS) * MAX_SETTLE_SALES` nested
   token transfers. Larger sets use several calls, each atomic.
2. Require the collection's and the payer's authorization once — the
   payer's single `require_auth` covers every nested token transfer in the
   batch.
3. Compute each sale's split and the batch aggregate with checked
   arithmetic, then stage the updated settlement totals by adding the
   aggregate to the stored summary (`ArithmeticOverflow` — checked against
   the existing totals, still before any transfer).
4. Transfer each sale in order, seller first and then each royalty entry in
   registration order. Duplicate addresses are accepted and receive the sum
   of their independently floored payments. A zero-rate entry or a payment
   that floors to zero produces no transfer. The sum paid to all recipients
   equals the batch's `royalties_paid` delta.
5. Only after every transfer succeeds, commit the summary once with the
   batch's aggregate deltas (`sales`, `gross_volume`, `royalties_paid`) and
   return the per-sale `Settlement`s in sale order.

Atomicity is all-or-nothing for the batch: a failure in any sale —
including a later sale's transfer after earlier sales fully succeeded —
rolls the whole invocation back, so balances and the summary are exactly as
they were before the call (no sale is half-settled).

## Compatibility

`set_royalty` and `get_royalty` are unchanged. `distribute` now takes the
full settlement context `(collection, token, payer, seller, amount)` — the
same parameter order as `settle_sale` — and pays the royalty share instead
of computing it. `settle_sale`, `settle_sales`, and
`get_settlement_summary`, `get_settlement_summary_for_token`, and
per-token settlement records are additive; the generated
`SorobanForgeMarketplaceRoyaltiesClient` gains all three automatically, and
`Settlement`/`SettlementSummary` are shared by both settlement
entrypoints.

## Storage & TTL Maintenance

Persistent storage: `Royalty` configuration records (`DataKey::Royalty(Address)`), multi-recipient splits (`DataKey::Splits(Address)`), collection max-rate caps (`DataKey::MaxCap(Address)`), price-bracket royalty tiers (`DataKey::Tiers(Address)`), `SettlementSummary` records (`DataKey::Summary(Address)`), per-token settlement records (`DataKey::SummaryByToken(collection, token)`), and per-recipient lifetime earnings (`DataKey::Earnings(recipient, token)`).

`get_collection_config(collection)` returns the full configuration snapshot
(`royalty`, `splits`, `tiers`, `max_royalty_cap`, and `pending_rotations`) in
one read-only result without extending storage TTL. `get_recipient_earnings(recipient, token)`
returns the running lifetime royalties paid to a recipient in that token
across `distribute`, `settle_sale`, and `settle_sales`, or zero before any
payout; totals live under their own `DataKey::Earnings` key and never decrease.

`set_royalty`, `set_royalty_splits`, `set_max_royalty_cap`, `set_royalty_tiers`, `distribute`, `settle_sale`, and `settle_sales` extend
persistent storage TTL on every write to a 30-day horizon
(`30 * DAY_IN_LEDGERS = 518,400` ledgers).

A permissionless public keeper entrypoint `touch_ttl(collection)` allows anyone to bump persistent storage TTL for a collection's `Royalty`, `Splits`, `MaxCap`, `Tiers`, and `Summary` records. If no royalty configuration exists for `collection`, `touch_ttl` returns `ForgeError::NotFound`.

`distribute`, `settle_sale`, and `settle_sales` also extend the `MaxCap` and `Tiers` entries when they are stored, so a collection that keeps settling sales keeps its whole configuration alive. A pending recipient rotation (`DataKey::PendingRotation(Address, Address)`) is the one exception: it is written once, by `propose_recipient_rotation`, and stays valid for 30 days from that proposal. Settlement and `touch_ttl` do not extend it, and proposing the rotation again renews it.

## Events

The contract emits typed on-chain lifecycle events for indexers and off-chain monitoring:

- `RoyaltyConfigured` (topic: `collection: Address`) — emitted when a royalty configuration is registered or updated via `set_royalty`. Contains `recipient` and `bps`.
- `MaxRoyaltyCapChanged` (topic: `collection: Address`) — emitted when a collection's maximum royalty cap is updated via `set_max_royalty_cap`. Contains `old_cap` and `new_cap` in basis points.
- `RoyaltyTiersCleared` (topic: `collection: Address`) — emitted when price-bracket tiers are cleared via `clear_royalty_tiers` or an empty `set_royalty_tiers`, containing `old_tiers` and the empty `new_tiers`.
- `SaleSettled` (topic: `collection: Address`) — emitted on sale settlement via `settle_sale` or `settle_sales`. Contains `token`, `payer`, `seller`, `royalty_recipient`, `gross_amount`, `seller_net`, and `royalty_share`.

## Per-Sale Split Override

`settle_sale_with_split` accepts an optional `SplitOverride { recipient, bps }`.
When present, it applies to this sale only and does not change the collection's
stored configuration. Rates from 0 through 10,000 basis points are valid;
larger rates fail before any transfer. The existing split helper, summary
accounting, and `SaleSettled` event are shared with `settle_sale`. Passing
`None` preserves existing configured behavior.
