import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { Account, Keypair, rpc, scValToNative, xdr } from "@stellar/stellar-sdk";
import { marketplace } from "../../dist/index.js";
import {
  ADDRESS_B,
  CONTRACT_ID,
  RPC_URL,
  TESTNET_PASSPHRASE,
  failedSimulation,
  nativeToScVal,
  successfulSimulation,
} from "./offline-client-test-utils.js";

/**
 * Runs every code sample in the marketplace integration guide against the real
 * generated marketplace client, with a scripted RPC server standing in for the
 * network, so the guide's method names, argument names, and result fields
 * cannot drift from the client.
 */
const GUIDE_PATH = new URL(
  "../../../../docs/contracts/marketplace-royalties-integration.md",
  import.meta.url,
);
const guide = readFileSync(GUIDE_PATH, "utf8");

type Sample = { name: string; code: string };

/** Every ```ts fence in the guide, in order, with its `guide-sample` name. */
function guideFences(): { info: string; code: string }[] {
  return [...guide.matchAll(/^```(\w+)([^\n]*)\n([\s\S]*?)^```$/gm)]
    .filter((match) => match[1] === "ts")
    .map((match) => ({ info: match[2].trim(), code: match[3] }));
}

function guideSamples(): Sample[] {
  return guideFences().map(({ info, code }) => {
    const name = /^guide-sample=([\w-]+)$/.exec(info)?.[1];
    assert.ok(name, `every ts fence in the guide must be a checked sample, found "${info}"`);
    return { name, code };
  });
}

const SALE_QUOTE = {
  gross: 25_000_000n,
  minimum_sale_amount: 0n,
  royalty_amount: 2_500_000n,
  royalty_bps: 1000n,
  seller_net: 22_500_000n,
  is_paused: false,
};
const SETTLEMENT = { royalty_share: 2_500_000n, seller_net: 22_500_000n };
const FIXTURES: Record<string, unknown> = {
  quote_sale: SALE_QUOTE,
  settle_sale: SETTLEMENT,
  settle_sales: [SETTLEMENT, { royalty_share: 4_000_000n, seller_net: 36_000_000n }],
};

/** Answers each simulation from the contract function the client invoked. */
class GuideRpcServer extends rpc.Server {
  readonly calls: { method: string; args: unknown[] }[] = [];
  constructor() {
    super(RPC_URL);
  }
  override async getAccount(address: string): Promise<Account> {
    return new Account(address, "0");
  }
  override async simulateTransaction(
    transaction: Parameters<rpc.Server["simulateTransaction"]>[0],
  ): Promise<rpc.Api.SimulateTransactionResponse> {
    const operation = transaction.operations[0] as unknown as { func: xdr.HostFunction };
    const invocation = operation.func.invokeContract();
    const method = invocation.functionName().toString();
    const args = invocation.args().map((arg) => scValToNative(arg));
    this.calls.push({ method, args });
    // The contract rejects a zero amount with `InvalidInput` (error code 3).
    if (method === "settle_sale" && args[4] === 0n) {
      return failedSimulation("HostError: Error(Contract, #3)");
    }
    return successfulSimulation(nativeToScVal(FIXTURES[method]));
  }
}

const AsyncFunction = Object.getPrototypeOf(async () => undefined).constructor as new (
  ...args: string[]
) => (...values: unknown[]) => Promise<void>;

function offlineClientClass(server: GuideRpcServer) {
  return class OfflineClient extends marketplace.Client {
    constructor(options: ConstructorParameters<typeof marketplace.Client>[0]) {
      super({ ...options, server });
    }
  };
}

const payer = Keypair.random().publicKey();
const signTransaction = async (transaction: string) => ({ signedTxXdr: transaction });

test("marketplace guide: every code sample runs against the generated client", async () => {
  const samples = guideSamples();
  assert.deepEqual(
    samples.map((sample) => sample.name),
    ["setup", "quote_sale", "authorize", "settle_sale", "settle_sales", "error-messages", "errors"],
  );

  const server = new GuideRpcServer();
  const shown: string[] = [];
  const scope: Record<string, unknown> = {
    Client: offlineClientClass(server),
    ForgeError: marketplace.ForgeError,
    contractId: CONTRACT_ID,
    rpcUrl: RPC_URL,
    signTransaction,
    collection: CONTRACT_ID,
    token: ADDRESS_B,
    payer,
    seller: Keypair.random().publicKey(),
    sellerA: Keypair.random().publicKey(),
    sellerB: Keypair.random().publicKey(),
    showUser: (message: string) => shown.push(message),
  };

  // The samples share one scope, in guide order, as a reader would run them.
  const program = samples.map((sample) => sample.code).join("\n");
  await new AsyncFunction(...Object.keys(scope), program)(...Object.values(scope));

  assert.deepEqual(
    server.calls.map((call) => call.method),
    ["quote_sale", "settle_sale", "settle_sales", "settle_sale"],
  );
  // Argument names are checked by the client's own encoding; check the values
  // reached the contract in the documented positions.
  assert.equal(server.calls[0].args[1], 25_000_000n);
  assert.equal((server.calls[2].args[3] as unknown[]).length, 2);
  assert.deepEqual(shown, ["Check the sale price."]);
});

test("marketplace guide: result fields and transaction methods exist on the client", async () => {
  const text = guideSamples().map((sample) => sample.code).join("\n") + guide;

  // Result fields the guide reads must be fields the contract types define.
  const fields: Record<string, Set<string>> = {
    quote: new Set(Object.keys(SALE_QUOTE)),
    settlement: new Set(Object.keys(SETTLEMENT)),
  };
  for (const [, variable, field] of text.matchAll(/\b(quote|settlement)\.([a-z_]+)\b/g)) {
    assert.ok(fields[variable].has(field), `${variable}.${field} is not a field of the client's result type`);
  }

  // Every client method and assembled-transaction method the guide mentions exists.
  const server = new GuideRpcServer();
  const OfflineClient = offlineClientClass(server);
  const client = new OfflineClient({
    contractId: CONTRACT_ID,
    networkPassphrase: TESTNET_PASSPHRASE,
    rpcUrl: RPC_URL,
    publicKey: payer,
    signTransaction,
  });
  const tx = (await client.settle_sale({
    collection: CONTRACT_ID,
    token: ADDRESS_B,
    payer,
    seller: payer,
    amount: 1n,
  })) as unknown as Record<string, unknown>;
  const clientMethods = new Set([...text.matchAll(/\bclient\.([a-z_]+)\(/g)].map((match) => match[1]));
  assert.deepEqual([...clientMethods].sort(), ["quote_sale", "settle_sale", "settle_sales"]);
  for (const method of clientMethods) {
    assert.equal(typeof (client as unknown as Record<string, unknown>)[method], "function", method);
  }
  const txMethods = new Set(
    [...text.matchAll(/\b(?:settleTx|batchTx)\.((?:sign|needs)[A-Za-z]+)/g)].map((match) => match[1]),
  );
  assert.ok(txMethods.has("signAndSend") && txMethods.has("signAuthEntries"));
  for (const method of txMethods) {
    assert.equal(typeof tx[method], "function", `assembled transaction method ${method}`);
  }
});

test("marketplace guide: the error table matches the client's ForgeError and covers every reachable error", () => {
  const table = [...guide.matchAll(/^\| (\d+) \| `(\w+)` \|/gm)].map(
    (match) => [Number(match[1]), match[2]] as const,
  );
  // quote_sale, settle_sale, and settle_sales return exactly these contract errors.
  assert.deepEqual(
    table.map(([code]) => code),
    [2, 3, 9, 11],
  );
  const forgeError = marketplace.ForgeError as Record<number, { message: string }>;
  for (const [code, name] of table) {
    assert.equal(forgeError[code].message, name, `error code ${code}`);
  }

  // The user-message mapping covers exactly the errors in the table.
  const mapping = guideSamples().find((sample) => sample.name === "error-messages")?.code ?? "";
  const mapped = [...mapping.matchAll(/^ {2}(\w+):/gm)].map((match) => match[1]);
  assert.deepEqual(mapped, table.map(([, name]) => name));
});
