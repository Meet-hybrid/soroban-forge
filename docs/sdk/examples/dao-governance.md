# DAO governance client

Uses [`shared.ts`](README.md#shared-helpers-sharedts). Set `SECRET_KEY` to a
funded testnet key belonging to a voter with governance tokens, and change the example values to
ones that exist on chain.

```ts
import { dao } from "@soroban-forge/escrow-client";
import { clientOptions, contracts, walletFromEnv, withRetry } from "./shared.js";

const proposal_id = 1n;

// Read, with retry. Simulation only: nothing is signed or submitted.
const reader = new dao.Client(clientOptions(contracts.dao));
const { result } = await withRetry(() => reader.get_proposal({ proposal_id }));

// Error path: a contract error comes back as an `Err` result.
if (result.isErr()) {
  console.error("get_proposal failed:", result.unwrapErr().message);
} else {
  console.log(result.unwrap());
}

// Write: build and simulate, check, then sign and submit.
const wallet = walletFromEnv();
const client = new dao.Client({ ...clientOptions(contracts.dao), ...wallet });
const tx = await withRetry(() => client.vote({ proposal_id, voter: wallet.publicKey, support: true }));

if (tx.result.isErr()) {
  console.error("vote would fail:", tx.result.unwrapErr().message);
} else {
  try {
    const sent = await tx.signAndSend();
    sent.result.unwrap();
    console.log("vote submitted:", sent.sendTransactionResponse?.hash);
  } catch (error) {
    // Do not resubmit blindly: read the state first.
    console.error("submission failed:", error);
  }
}
```
