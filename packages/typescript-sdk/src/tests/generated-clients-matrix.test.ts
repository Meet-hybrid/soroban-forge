import test from "node:test";
import assert from "node:assert/strict";
import { rpc } from "@stellar/stellar-sdk";
import {
  escrow,
  dao,
  vesting,
  multisig,
  subscription,
  marketplace,
  decodeContractResult,
  pollTransactionStatus,
  ForgeSdkError,
} from "../../dist/index.js";
import {
  CONTRACT_ID,
  ADDRESS_A,
  ADDRESS_B,
  TESTNET_PASSPHRASE,
  RPC_URL,
  FixtureRpcServer,
  successfulSimulation,
  failedSimulation,
  nativeToScVal,
} from "./offline-client-test-utils.js";

type ClientCase = {
  name: string;
  create: (server: rpc.Server) => unknown;
  forgeError: Record<number, { message: string }>;
  reads: Array<{
    label: string;
    retval: ReturnType<typeof nativeToScVal>;
    invoke: (client: never) => Promise<{ result: unknown }>;
    expected: unknown;
  }>;
  writes: Array<{
    label: string;
    retval: ReturnType<typeof nativeToScVal>;
    invoke: (client: never) => Promise<{ result: unknown }>;
    expected: unknown;
  }>;
};

const CLIENT_CASES: ClientCase[] = [
  {
    name: "escrow",
    create: (server) => new escrow.Client({ contractId: CONTRACT_ID, networkPassphrase: TESTNET_PASSPHRASE, rpcUrl: RPC_URL, server }),
    forgeError: escrow.ForgeError,
    reads: [
      {
        label: "get_arbiter_fee_bps",
        retval: nativeToScVal(250, { type: "u32" }),
        invoke: (c: escrow.Client) => c.get_arbiter_fee_bps({ escrow_id: 1n }),
        expected: 250,
      },
      {
        label: "get_release_request (none)",
        retval: nativeToScVal(null),
        invoke: (c: escrow.Client) => c.get_release_request({ escrow_id: 1n }),
        expected: null,
      },
    ],
    writes: [
      {
        label: "create_basket (nested assets)",
        retval: nativeToScVal(11n, { type: "u64" }),
        invoke: (c: escrow.Client) =>
          c.create_basket({
            buyer: ADDRESS_A,
            seller: ADDRESS_B,
            arbiter: ADDRESS_A,
            assets: [{ token: ADDRESS_B, amount: 500n, released: 0n }],
            timeout: 1_000n,
          }),
        expected: 11n,
      },
      {
        label: "release_partial",
        retval: nativeToScVal(null),
        invoke: (c: escrow.Client) => c.release_partial({ escrow_id: 11n, amount: 250n }),
        expected: null,
      },
    ],
  },
  {
    name: "dao",
    create: (server) => new dao.Client({ contractId: CONTRACT_ID, networkPassphrase: TESTNET_PASSPHRASE, rpcUrl: RPC_URL, server }),
    forgeError: dao.ForgeError,
    reads: [
      {
        label: "get_voting_power",
        retval: nativeToScVal(10_000n, { type: "i128" }),
        invoke: (c: dao.Client) => c.get_voting_power({ account: ADDRESS_A }),
        expected: 10_000n,
      },
      {
        label: "get_delegate (none)",
        retval: nativeToScVal(null),
        invoke: (c: dao.Client) => c.get_delegate({ account: ADDRESS_A }),
        expected: null,
      },
    ],
    writes: [
      {
        label: "vote",
        retval: nativeToScVal(null),
        invoke: (c: dao.Client) => c.vote({ proposal_id: 1n, voter: ADDRESS_A, support: true }),
        expected: null,
      },
      {
        label: "execute",
        retval: nativeToScVal(null),
        invoke: (c: dao.Client) => c.execute({ proposal_id: 1n }),
        expected: null,
      },
    ],
  },
  {
    name: "vesting",
    create: (server) => new vesting.Client({ contractId: CONTRACT_ID, networkPassphrase: TESTNET_PASSPHRASE, rpcUrl: RPC_URL, server }),
    forgeError: vesting.ForgeError,
    reads: [
      {
        label: "claimable",
        retval: nativeToScVal(400n, { type: "i128" }),
        invoke: (c: vesting.Client) => c.claimable({ schedule_id: 1n }),
        expected: 400n,
      },
      {
        label: "claimable_for",
        retval: nativeToScVal(250n, { type: "i128" }),
        invoke: (c: vesting.Client) => c.claimable_for({ schedule_id: 1n, beneficiary: ADDRESS_B }),
        expected: 250n,
      },
    ],
    writes: [
      {
        label: "create_tranche_schedule (nested tranches)",
        retval: nativeToScVal(3n, { type: "u64" }),
        invoke: (c: vesting.Client) =>
          c.create_tranche_schedule({
            funder: ADDRESS_A,
            beneficiary: ADDRESS_B,
            token: ADDRESS_A,
            tranches: [
              { amount: 100n, unlock_at: 500n },
              { amount: 200n, unlock_at: 1_000n },
            ],
          }),
        expected: 3n,
      },
      {
        label: "claim",
        retval: nativeToScVal(100n, { type: "i128" }),
        invoke: (c: vesting.Client) => c.claim({ schedule_id: 3n }),
        expected: 100n,
      },
    ],
  },
  {
    name: "multisig",
    create: (server) => new multisig.Client({ contractId: CONTRACT_ID, networkPassphrase: TESTNET_PASSPHRASE, rpcUrl: RPC_URL, server }),
    forgeError: multisig.ForgeError,
    reads: [
      {
        label: "get_tx_count",
        retval: nativeToScVal(5n, { type: "u64" }),
        invoke: (c: multisig.Client) => c.get_tx_count(),
        expected: 5n,
      },
      {
        label: "get_threshold",
        retval: nativeToScVal(2, { type: "u32" }),
        invoke: (c: multisig.Client) => c.get_threshold(),
        expected: 2,
      },
    ],
    writes: [
      {
        label: "submit_call (nested args + option)",
        retval: nativeToScVal(6n, { type: "u64" }),
        invoke: (c: multisig.Client) =>
          c.submit_call({
            submitter: ADDRESS_A,
            target: ADDRESS_B,
            fn_name: "ping",
            args: [1, "ok"],
            expiry: 9_999n,
          }),
        expected: 6n,
      },
      {
        label: "execute",
        retval: nativeToScVal(null),
        invoke: (c: multisig.Client) => c.execute({ tx_id: 6n }),
        expected: null,
      },
    ],
  },
  {
    name: "subscription",
    create: (server) => new subscription.Client({ contractId: CONTRACT_ID, networkPassphrase: TESTNET_PASSPHRASE, rpcUrl: RPC_URL, server }),
    forgeError: subscription.ForgeError,
    reads: [
      {
        label: "get_subscription_count",
        retval: nativeToScVal(7n, { type: "u64" }),
        invoke: (c: subscription.Client) => c.get_subscription_count(),
        expected: 7n,
      },
      {
        label: "get_trial_end (none)",
        retval: nativeToScVal(null),
        invoke: (c: subscription.Client) => c.get_trial_end({ subscription_id: 1n }),
        expected: null,
      },
    ],
    writes: [
      {
        label: "subscribe_with_trial",
        retval: nativeToScVal(8n, { type: "u64" }),
        invoke: (c: subscription.Client) =>
          c.subscribe_with_trial({
            subscriber: ADDRESS_A,
            provider: ADDRESS_B,
            token: ADDRESS_A,
            amount: 1_000n,
            period: 86_400n,
            trial_seconds: 604_800n,
          }),
        expected: 8n,
      },
      {
        label: "cancel",
        retval: nativeToScVal(null),
        invoke: (c: subscription.Client) => c.cancel({ subscription_id: 8n }),
        expected: null,
      },
    ],
  },
  {
    name: "marketplace",
    create: (server) => new marketplace.Client({ contractId: CONTRACT_ID, networkPassphrase: TESTNET_PASSPHRASE, rpcUrl: RPC_URL, server }),
    forgeError: marketplace.ForgeError,
    reads: [
      {
        label: "get_max_royalty_cap",
        retval: nativeToScVal(1_000, { type: "u32" }),
        invoke: (c: marketplace.Client) => c.get_max_royalty_cap({ collection: ADDRESS_A }),
        expected: 1_000,
      },
      {
        label: "get_recipient_earnings",
        retval: nativeToScVal(2_500n, { type: "i128" }),
        invoke: (c: marketplace.Client) => c.get_recipient_earnings({ recipient: ADDRESS_B, token: ADDRESS_A }),
        expected: 2_500n,
      },
    ],
    writes: [
      {
        label: "set_royalty_splits (nested shares)",
        retval: nativeToScVal(null),
        invoke: (c: marketplace.Client) =>
          c.set_royalty_splits({
            collection: ADDRESS_A,
            recipients: [
              { recipient: ADDRESS_A, bps: 300 },
              { recipient: ADDRESS_B, bps: 200 },
            ],
          }),
        expected: null,
      },
      {
        label: "set_royalty",
        retval: nativeToScVal(null),
        invoke: (c: marketplace.Client) => c.set_royalty({ collection: ADDRESS_A, recipient: ADDRESS_B, bps: 500 }),
        expected: null,
      },
    ],
  },
];

function unwrapResult(res: unknown): unknown {
  if (res && typeof res === "object" && "unwrap" in res && typeof (res as { unwrap: unknown }).unwrap === "function") {
    return (res as { unwrap: () => unknown }).unwrap();
  }
  return res;
}

for (const entry of CLIENT_CASES) {
  test(`${entry.name}: executes >=2 reads and >=2 writes with golden result shapes`, async () => {
    for (const readCase of entry.reads) {
      const server = new FixtureRpcServer(successfulSimulation(readCase.retval));
      const client = entry.create(server) as never;
      const tx = await readCase.invoke(client);
      assert.deepEqual(unwrapResult(tx.result), readCase.expected, `${entry.name}.${readCase.label}`);
      assert.equal(server.simulationCount, 1);
    }

    for (const writeCase of entry.writes) {
      const server = new FixtureRpcServer(successfulSimulation(writeCase.retval));
      const client = entry.create(server) as never;
      const tx = await writeCase.invoke(client);
      assert.deepEqual(unwrapResult(tx.result), writeCase.expected, `${entry.name}.${writeCase.label}`);
      assert.equal(server.simulationCount, 1);
    }
  });

  test(`${entry.name}: maps contract error, RPC error, timeout, and malformed response`, async () => {
    // 1. Contract error mapping
    const contractErr = decodeContractResult({ ok: false, error: 4 });
    assert.deepEqual(contractErr, {
      ok: false,
      error: {
        code: 4,
        name: entry.forgeError[4]?.message,
        message: entry.forgeError[4]?.message,
        raw: 4,
      },
    });

    // 2. RPC simulation error
    const rpcErrServer = new FixtureRpcServer(failedSimulation(`${entry.name} rpc failure`));
    const client = entry.create(rpcErrServer) as never;
    const failedTx = await entry.writes[0].invoke(client);
    assert.throws(() => failedTx.result, new RegExp(`${entry.name} rpc failure`));

    // 3. Timeout error via transaction polling
    const timeoutPoller = {
      async getTransaction(): Promise<rpc.Api.GetTransactionResponse> {
        return { status: rpc.Api.GetTransactionStatus.NOT_FOUND } as rpc.Api.GetTransactionResponse;
      },
    };
    await assert.rejects(
      () => pollTransactionStatus(timeoutPoller, `${entry.name}-hash`, { maxAttempts: 2, intervalMs: 1, sleep: async () => {} }),
      (err: unknown) => err instanceof ForgeSdkError && err.stage === "timeout",
    );

    // 4. Malformed response
    const malformed = decodeContractResult("not-an-object");
    assert.equal(malformed.ok, false);
    if (!malformed.ok) {
      assert.match(malformed.error.message, /Malformed contract result payload/);
    }
  });

  test(`${entry.name}: parallel calls do not corrupt shared state`, async () => {
    const server = new FixtureRpcServer(successfulSimulation(entry.reads[0].retval));
    const client = entry.create(server) as never;
    const results = await Promise.all([
      entry.reads[0].invoke(client),
      entry.reads[0].invoke(client),
      entry.reads[0].invoke(client),
    ]);
    assert.equal(server.simulationCount, 3);
    for (const tx of results) {
      assert.deepEqual(unwrapResult(tx.result), entry.reads[0].expected);
    }
  });
}

test("retry/backoff: pollTransactionStatus retries transient NOT_FOUND before succeeding", async () => {
  let calls = 0;
  const delays: number[] = [];
  const poller = {
    async getTransaction(): Promise<rpc.Api.GetTransactionResponse> {
      calls += 1;
      if (calls < 3) {
        return { status: rpc.Api.GetTransactionStatus.NOT_FOUND } as rpc.Api.GetTransactionResponse;
      }
      return { status: rpc.Api.GetTransactionStatus.SUCCESS } as rpc.Api.GetTransactionResponse;
    },
  };
  const response = await pollTransactionStatus(poller, "tx-retry-hash", {
    maxAttempts: 5,
    intervalMs: 25,
    sleep: async (ms) => {
      delays.push(ms);
    },
  });
  assert.equal(response.status, rpc.Api.GetTransactionStatus.SUCCESS);
  assert.equal(calls, 3);
  assert.deepEqual(delays, [25, 25]);
});
