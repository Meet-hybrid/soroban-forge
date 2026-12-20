# Vesting client

Uses [`shared.ts`](README.md#shared-helpers-sharedts). Set `SECRET_KEY` to a
funded testnet key belonging to the current beneficiary, and change the example values to
ones that exist on chain.

```ts
import { vesting } from "@soroban-forge/escrow-client";
import { clientOptions, contracts, walletFromEnv, withRetry } from "./shared.js";

const schedule_id = 1n;

// Read, with retry. Simulation only: nothing is signed or submitted.
const reader = new vesting.Client(clientOptions(contracts.vesting));
const { result } = await withRetry(() => reader.claimable({ schedule_id }));

// Error path: a contract error comes back as an `Err` result.
if (result.isErr()) {
  console.error("claimable failed:", result.unwrapErr().message);
} else {
  console.log("claimable:", result.unwrap());
}

// Write: build and simulate, check, then sign and submit.
const wallet = walletFromEnv();
const client = new vesting.Client({ ...clientOptions(contracts.vesting), ...wallet });
const tx = await withRetry(() => client.claim({ schedule_id }));

if (tx.result.isErr()) {
  console.error("claim would fail:", tx.result.unwrapErr().message);
} else {
  try {
    const sent = await tx.signAndSend();
    sent.result.unwrap();
    console.log("claim submitted:", sent.sendTransactionResponse?.hash);
  } catch (error) {
    // Do not resubmit blindly: read the state first.
    console.error("submission failed:", error);
  }
}
```
