# Escrow client

Uses [`shared.ts`](README.md#shared-helpers-sharedts). Set `SECRET_KEY` to a
funded testnet key belonging to the buyer, and change the example values to
ones that exist on chain.

```ts
import { escrow } from "@soroban-forge/escrow-client";
import { clientOptions, contracts, walletFromEnv, withRetry } from "./shared.js";

const escrow_id = 1n;

// Read, with retry. Simulation only: nothing is signed or submitted.
const reader = new escrow.Client(clientOptions(contracts.escrow));
const { result } = await withRetry(() => reader.get_status({ escrow_id }));

// Error path: a contract error comes back as an `Err` result.
if (result.isErr()) {
  console.error("get_status failed:", result.unwrapErr().message);
} else {
  console.log("status:", result.unwrap().tag);
}

// Write: build and simulate, check, then sign and submit.
const wallet = walletFromEnv();
const client = new escrow.Client({ ...clientOptions(contracts.escrow), ...wallet });
const tx = await withRetry(() => client.deposit({ escrow_id }));

if (tx.result.isErr()) {
  console.error("deposit would fail:", tx.result.unwrapErr().message);
} else {
  try {
    const sent = await tx.signAndSend();
    sent.result.unwrap();
    console.log("deposit submitted:", sent.sendTransactionResponse?.hash);
  } catch (error) {
    // Do not resubmit blindly: read the state first.
    console.error("submission failed:", error);
  }
}
```
