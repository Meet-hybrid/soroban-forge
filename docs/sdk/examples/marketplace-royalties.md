# Marketplace royalties client

Uses [`shared.ts`](README.md#shared-helpers-sharedts). Set `SECRET_KEY` to a
funded testnet key belonging to the collection account, and change the example values to
ones that exist on chain.

```ts
import { marketplace } from "@soroban-forge/escrow-client";
import { clientOptions, contracts, walletFromEnv, withRetry } from "./shared.js";

const collection = walletFromEnv().publicKey;

// Read, with retry. Simulation only: nothing is signed or submitted.
const reader = new marketplace.Client(clientOptions(contracts.marketplace));
const { result } = await withRetry(() => reader.quote_sale({ collection, amount: 10_000_000n }));

// Error path: a contract error comes back as an `Err` result.
if (result.isErr()) {
  console.error("quote_sale failed:", result.unwrapErr().message);
} else {
  console.log(result.unwrap());
}

// Write: build and simulate, check, then sign and submit.
const wallet = walletFromEnv();
const client = new marketplace.Client({ ...clientOptions(contracts.marketplace), ...wallet });
const tx = await withRetry(() => client.set_royalty({ collection, recipient: wallet.publicKey, bps: 500 }));

if (tx.result.isErr()) {
  console.error("set_royalty would fail:", tx.result.unwrapErr().message);
} else {
  try {
    const sent = await tx.signAndSend();
    sent.result.unwrap();
    console.log("set_royalty submitted:", sent.sendTransactionResponse?.hash);
  } catch (error) {
    // Do not resubmit blindly: read the state first.
    console.error("submission failed:", error);
  }
}
```
