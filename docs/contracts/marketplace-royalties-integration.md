# Marketplace Royalties Integration Guide

How a marketplace prices a sale, gets it authorized, and settles it with the
`marketplace-royalties` contract through the TypeScript client
(`Client` and `ForgeError` from `@soroban-forge/marketplace-royalties-client`,
also exported as `marketplace.Client` and `marketplace.ForgeError` by the SDK
package): quote, authorize, `settle_sale`,
`settle_sales`, and what to show the user when something fails.
The contract interface itself is documented in the
[Marketplace Royalties Reference](./marketplace-royalties.md).

Amounts are `bigint` values in the token's smallest unit (stroops for a
7-decimal token). The addresses used below are yours to supply:

| Name | What it is |
| --- | --- |
| `contractId` | The deployed marketplace-royalties contract |
| `collection` | The collection whose royalty configuration applies to the sale |
| `token` | The SEP-41 token the sale is paid in |
| `payer` | The buyer's account, which pays the seller and the royalty recipients |
| `seller`, `sellerA`, `sellerB` | The account(s) receiving the sale proceeds |

Every sample in this guide is run against the real generated client by
`packages/typescript-sdk/src/tests/marketplace-guide.test.ts`, so the method
names, argument names, and result fields shown here cannot drift from the
client.

## 1. Create the client

```ts guide-sample=setup
const client = new Client({
  contractId,
  networkPassphrase: "Test SDF Network ; September 2015",
  rpcUrl,
  publicKey: payer, // the account that submits the transaction
  signTransaction, // from the buyer's wallet
});
```

## 2. Quote the sale

`quote_sale` is a read-only simulation. It returns the contract's own split
for an amount — the same numbers settlement will pay, floor rounding
included — so the price breakdown you show the buyer is the one they are
charged. It needs no signature.

```ts guide-sample=quote_sale
const amount = 25_000_000n; // 2.5 tokens at 7 decimals
const quoteTx = await client.quote_sale({ collection, amount });
const quote = quoteTx.result.unwrap();

// royalty_amount + seller_net always equals gross.
const total = quote.royalty_amount + quote.seller_net;
const royaltyPercent = Number(quote.royalty_bps) / 100;
```

`quote.royalty_bps` is the effective rate for this amount (a price bracket
may apply), `quote.royalty_amount` is the royalty paid out across all
recipients, and `quote.seller_net` is what the seller receives.

To price a cart, call `quote_sale` once per item. The contract also exposes
`quote_sales(collection, sales)`, a read-only batch quote that takes the same
`sales` argument as `settle_sales`, returns every per-sale quote plus the
batch totals, and fails with exactly the errors `settle_sales` would. Call it
to check a whole batch before building the settlement transaction, once your
generated client includes it.

## 3. Authorize the payment

There is no token allowance to set up. `settle_sale` and `settle_sales` move
tokens with the payer's own authorization, and that one authorization covers
every nested token transfer — the seller's payment and each royalty
recipient's payment. Two accounts must authorize the settlement call:

- the **payer**, whose single authorization covers all the token transfers;
- the **collection**, which confirms the sale belongs to it.

The payer also needs enough balance in `token`, and the seller and every
royalty recipient must be able to hold it (a trustline for a Stellar asset
contract token). When the payer is the transaction's source account, its
authorization is part of the transaction signature. Otherwise, after
simulating, ask which addresses still have to sign authorization entries:

```ts guide-sample=authorize
const settleTx = await client.settle_sale({
  collection,
  token,
  payer,
  seller,
  amount,
});
// Addresses (besides the transaction source) that must sign auth entries.
const signers = settleTx.needsNonInvokerSigningBy();
```

Each address in `signers` signs its entries with `settleTx.signAuthEntries`
before the transaction is signed and sent.

## 4. Settle one sale

`settle_sale` pays the seller, then each royalty recipient, atomically: if any
transfer fails, nothing moves. Simulating returns the `Settlement` the sale
will produce, so the buyer sees the final numbers before they sign.

```ts guide-sample=settle_sale
const settlement = settleTx.result.unwrap();
const sellerGets = settlement.seller_net;
const royaltyPaid = settlement.royalty_share;
```

Then sign and submit with `settleTx.signAndSend()`. The settlement is final
when that transaction succeeds.

## 5. Settle a batch

`settle_sales` settles up to **20** sales of one collection in one
transaction with one payer authorization. It is all-or-nothing: every input
is validated and every split computed before the first transfer, and a
failure in any sale rolls the whole batch back. Each sale is a
`[seller, amount]` pair, and the settlements come back in sale order.

```ts guide-sample=settle_sales
const sales = [
  [sellerA, 25_000_000n],
  [sellerB, 40_000_000n],
]; // at most 20 entries
const batchTx = await client.settle_sales({ collection, token, payer, sales });
const settlements = batchTx.result.unwrap();

const totalRoyalty = settlements.reduce(
  (sum, settlement) => sum + settlement.royalty_share,
  0n,
);
```

Split larger carts into batches of 20 or fewer. As with `settle_sale`, sign
the payer's and collection's authorization entries as described in step 3,
then call `batchTx.signAndSend()`.

## 6. Handle errors

`quote_sale`, `settle_sale`, and `settle_sales` can return exactly these
contract errors. The client reports a contract error as an `Err` on
`tx.result`, but its `message` is the contract's description text, so branch
on the error code instead: a failed simulation carries it as
`Error(Contract, #<code>)`, and the client's `ForgeError` table maps the code
to the error name.

| Code | Error | When it happens | What to show the user |
| --- | --- | --- | --- |
| 2 | `NotFound` | The collection has no royalty configuration. | "Royalties aren't set up for this collection yet." Do not retry; the creator must configure royalties first. |
| 3 | `InvalidInput` | An amount is zero or negative, or a batch is empty or has more than 20 sales. | "Check the sale price." In a cart, drop the invalid item or split the batch into groups of 20 or fewer. |
| 9 | `ArithmeticOverflow` | An amount, or the collection's running totals, is too large to compute. | "This amount is too large to process." Reject the listing price. |
| 11 | `TokenTransferFailed` | A token transfer failed: not enough balance, a missing trustline, a deauthorized account, or the wrong token address. | "Payment failed. Check your balance and that every account can receive this token." Nothing was charged; the whole settlement rolled back. |

Two failures are not contract errors and never reach the `Err` branch:

- **Missing authorization** — the payer or the collection did not sign, so
  simulation or submission fails at the host. Prompt the buyer to approve in
  their wallet, or have the collection sign.
- **Network or RPC failure** — the simulation or submission could not
  complete. Offer a retry; it is safe, because a failed settlement changes
  nothing.

The mapping below turns an error into the text shown to the buyer. Keep a
fallback for any other error name:

```ts guide-sample=error-messages
const USER_MESSAGES = {
  NotFound: "Royalties aren't set up for this collection yet.",
  InvalidInput: "Check the sale price.",
  ArithmeticOverflow: "This amount is too large to process.",
  TokenTransferFailed:
    "Payment failed. Check your balance and that every account can receive this token.",
};
```

```ts guide-sample=errors
// Maps a failed simulation to a ForgeError name, or undefined for any
// failure that is not a contract error.
function contractErrorName(tx) {
  const code = /Error\(Contract, #(\d+)\)/.exec(tx.simulation?.error ?? "")?.[1];
  return code ? ForgeError[Number(code)]?.message : undefined;
}

const failedTx = await client.settle_sale({
  collection,
  token,
  payer,
  seller,
  amount: 0n,
});
const name = contractErrorName(failedTx);
if (name) {
  showUser(USER_MESSAGES[name] ?? `Unexpected error: ${name}`);
}
```

The same `Error(Contract, #<code>)` text appears in the error raised when a
submitted transaction fails, so the same lookup applies after `signAndSend`.

## 7. Keep the configuration alive

Settlement extends the lifetime of the collection's royalty configuration,
split, cap, price tiers, and totals, so a collection that keeps selling needs
no maintenance. For an idle collection, anyone can call `touch_ttl` to extend
them. A pending recipient rotation is not extended by either; it stays valid
for 30 days from its proposal. See
[Storage & TTL Maintenance](./marketplace-royalties.md#storage--ttl-maintenance).
