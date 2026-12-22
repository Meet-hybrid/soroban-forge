# Subscription payments client

Uses [`shared.ts`](README.md#shared-helpers-sharedts). Set `SECRET_KEY` to a
funded testnet key belonging to the provider, and change the example values to
ones that exist on chain.

```ts
import { subscription } from "@soroban-forge/escrow-client";
import { clientOptions, contracts, walletFromEnv, withRetry } from "./shared.js";

const subscription_id = 1n;

// Read, with retry. Simulation only: nothing is signed or submitted.
const reader = new subscription.Client(clientOptions(contracts.subscription));
const { result } = await withRetry(() => reader.quote_period({ subscription_id }));

// Error path: a contract error comes back as an `Err` result.
if (result.isErr()) {
  console.error("quote_period failed:", result.unwrapErr().message);
} else {
  console.log("next charge:", result.unwrap());
}

// Write: build and simulate, check, then sign and submit.
const wallet = walletFromEnv();
const client = new subscription.Client({ ...clientOptions(contracts.subscription), ...wallet });
const tx = await withRetry(() => client.charge({ subscription_id }));

if (tx.result.isErr()) {
  console.error("charge would fail:", tx.result.unwrapErr().message);
} else {
  try {
    const sent = await tx.signAndSend();
    sent.result.unwrap();
    console.log("charge submitted:", sent.sendTransactionResponse?.hash);
  } catch (error) {
    // Do not resubmit blindly: read the state first.
    console.error("submission failed:", error);
  }
}
```
