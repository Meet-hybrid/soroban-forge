# TypeScript client examples

One page per generated client, each with a read, a signed write, an error path
and a retry:

- [Escrow](escrow.md)
- [Vesting](vesting.md)
- [Multi-sig wallet](multi-sig-wallet.md)
- [Subscription payments](subscription-payments.md)
- [Marketplace royalties](marketplace-royalties.md)
- [DAO governance](dao-governance.md)

All six use the unified SDK,
[`@soroban-forge/escrow-client`](../../../packages/typescript-sdk/README.md).

## Shared helpers (`shared.ts`)

Every page imports this file.

```ts
import { Keypair, contract, networks } from "@soroban-forge/escrow-client";

export const contracts = networks.testnet.contracts;
export const networkPassphrase = networks.testnet.networkPassphrase;

export function clientOptions(contractId: string) {
  return {
    contractId,
    networkPassphrase,
    rpcUrl: "https://soroban-testnet.stellar.org",
  };
}

/** Signing options for one testnet key. Never commit or log the secret. */
export function walletFromEnv(name = "SECRET_KEY") {
  const secret = process.env[name];
  if (!secret) throw new Error(`${name} is not set`);
  const keypair = Keypair.fromSecret(secret);
  return {
    publicKey: keypair.publicKey(),
    ...contract.basicNodeSigner(keypair, networkPassphrase),
  };
}

/** Retries work that has not submitted a transaction, with backoff. */
export async function withRetry<T>(work: () => Promise<T>, attempts = 3): Promise<T> {
  for (let attempt = 1; ; attempt += 1) {
    try {
      return await work();
    } catch (error) {
      if (attempt >= attempts) throw error;
      await new Promise((resolve) => setTimeout(resolve, 500 * 2 ** (attempt - 1)));
    }
  }
}
```

## Retrying writes

Wrap only the call that builds and simulates a transaction. If
`signAndSend` throws, the transaction may still have reached the network, so
read the contract state before sending it again.
