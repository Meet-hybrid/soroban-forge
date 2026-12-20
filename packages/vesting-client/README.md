# @soroban-forge/vesting-client

Generated TypeScript client for the **Soroban Forge vesting contract**:
time/condition-based token release schedules with cliff support.

The client is generated **offline** from the contract's WASM ABI by the Stellar
CLI, so every method is fully typed and carries the doc comments from the
contract source.

## Install

```bash
npm install
npm run build   # emits dist/
```

## Usage

```ts
import { Client } from "@soroban-forge/vesting-client";

const client = new Client({
  rpcUrl: "https://soroban-testnet.stellar.org", // or your own RPC
  networkPassphrase: "Test SDF Network ; September 2015",
  contractId: "…", // the deployed contract id
});

// Reads are simulated. Writes also need `publicKey` and `signTransaction`
// in the client options, and are submitted with `signAndSend()`.
const { result } = await client.claimable({ schedule_id: 1n });
```

Signers/wallets are supplied per call via `MethodOptions` (`sign`, `simulate`,
etc.) — see the
[stellar-sdk contract client docs](https://stellar.github.io/js-stellar-sdk/).

## Examples

[Worked example (read, write, errors, retry)](../../docs/sdk/examples/vesting.md).

## Provenance

Regenerate after any contract interface change:

```bash
bash scripts/generate-clients.sh
```

The script rebuilds the contract WASM and runs
`stellar contract bindings typescript --wasm … --output-dir packages/vesting-client --overwrite`.