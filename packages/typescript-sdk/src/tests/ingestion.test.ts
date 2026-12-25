import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, rmSync, existsSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import {
  FileIngestionStore,
  IngestionFatalError,
  MemoryIngestionStore,
  createIngestor,
  createRpcIngestionSource,
  mapRpcEvent,
  renderPrometheusMetrics,
  type IngestionAlert,
  type IngestionRpc,
  type RpcEventsRequest,
  type RpcServerLike,
} from "../ingestion.js";
import { loadFixtureEvents, normalizeEvents } from "../indexer.js";

type RawEvent = Record<string, unknown> & {
  ledger: number;
  eventIndex: number;
  contractId: string;
  id: string;
};

const NETWORK = "Test SDF Network ; September 2015";
const FIXTURES = [
  "escrow",
  "vesting",
  "multi-sig-wallet",
  "dao-governance",
  "subscription-payments",
  "marketplace-royalties",
] as const;

/** A scripted chain standing in for the RPC: events, ledger hashes and a movable tip. */
class MockChain implements IngestionRpc {
  events: RawEvent[] = [];
  salt = new Map<number, string>();
  latestLedger = 0;
  requests: RpcEventsRequest[] = [];
  failNext = 0;

  hashOf(sequence: number): string {
    return `hash-${sequence}-${this.salt.get(sequence) ?? "a"}`;
  }

  /** Change the hash of every ledger from `from` upward, as a reorg would. */
  reorgFrom(from: number, label: string): void {
    for (let ledger = from; ledger <= this.latestLedger; ledger += 1) {
      this.salt.set(ledger, label);
    }
  }

  async getEvents(request: RpcEventsRequest) {
    this.requests.push(request);
    if (this.failNext > 0) {
      this.failNext -= 1;
      throw new Error("rpc unavailable");
    }
    const key = (event: RawEvent) => event.ledger * 1_000 + event.eventIndex;
    const sorted = this.events
      .filter((event) => request.contractIds.includes(event.contractId))
      .sort((a, b) => key(a) - key(b));
    let from = 0;
    if (request.cursor !== undefined) {
      const [ledger, index] = request.cursor.split("-").map(Number);
      from = sorted.findIndex((event) => key(event) > ledger * 1_000 + index);
      from = from === -1 ? sorted.length : from;
    } else {
      const start = request.startLedger ?? 0;
      from = sorted.findIndex((event) => event.ledger >= start);
      from = from === -1 ? sorted.length : from;
    }
    const page = sorted.slice(from, from + request.limit);
    const last = page[page.length - 1];
    return {
      events: page,
      ...(last ? { cursor: `${last.ledger}-${last.eventIndex}` } : {}),
      latestLedger: this.latestLedger,
    };
  }

  async getLedgerHash(sequence: number): Promise<string | undefined> {
    return sequence <= this.latestLedger ? this.hashOf(sequence) : undefined;
  }
}

/** Re-home a fixture's payloads onto unique ledgers and a distinct contract so ids never collide. */
function rehome(name: string, baseLedger: number): RawEvent[] {
  const contractId = `C${name.toUpperCase().replace(/[^A-Z]/g, "")}`;
  return loadFixtureEvents(name).map((event, index) => {
    const ledger = baseLedger + index;
    return {
      type: "contract",
      contractId,
      ledger,
      ledgerClosedAt: event.ledgerClosedAt,
      transactionHash: `tx-${name}-${index}`,
      operationIndex: 0,
      eventIndex: 0,
      id: `${ledger}-0`,
      pagingToken: `${ledger}-0`,
      inSuccessfulContractCall: true,
      topic: event.topic,
      value: event.value,
    };
  });
}

function build(options: { store?: MemoryIngestionStore; pageSize?: number } = {}) {
  const chain = new MockChain();
  const alerts: IngestionAlert[] = [];
  return {
    chain,
    alerts,
    store: options.store ?? new MemoryIngestionStore(),
    make(store: MemoryIngestionStore = options.store ?? new MemoryIngestionStore()) {
      return createIngestor({
        rpc: chain,
        store,
        network: NETWORK,
        contractIds: Array.from(new Set(chain.events.map((event) => event.contractId))),
        startLedger: 1,
        pageSize: options.pageSize ?? 4,
        confirmationWindow: 32,
        onAlert: (alert) => alerts.push(alert),
      });
    },
  };
}

test("ingests all six contract streams across pages and matches the fixture schema", async () => {
  const env = build({ pageSize: 5 });
  let base = 100;
  const expected: RawEvent[] = [];
  for (const name of FIXTURES) {
    const events = rehome(name, base);
    base += events.length + 10;
    env.chain.events.push(...events);
    expected.push(...events);
  }
  env.chain.latestLedger = base + 5;

  const ingestor = env.make(env.store);
  const result = await ingestor.tick();
  assert.equal(result.caughtUp, true);
  assert.ok(result.pages > 1, "small page size must force cursor pagination");

  const stored = await ingestor.events();
  assert.deepEqual(stored, normalizeEvents(expected));

  const fixtureKeys = Object.keys(loadFixtureEvents("escrow")[0]).sort();
  for (const record of stored) {
    assert.deepEqual(Object.keys(record).filter((k) => k !== "entityId").sort(), fixtureKeys.filter((k) => k !== "entityId"));
  }
  for (const name of FIXTURES) {
    const types = new Set(loadFixtureEvents(name).map((event) => event.eventType));
    const contractId = `C${name.toUpperCase().replace(/[^A-Z]/g, "")}`;
    const ingested = new Set(
      stored.filter((event) => event.contractId === contractId).map((event) => event.eventType),
    );
    assert.deepEqual(ingested, types, `${name} event types must survive ingestion`);
  }
});

test("the unmodified escrow fixture round-trips byte for byte", async () => {
  const env = build({ pageSize: 10 });
  env.chain.events = loadFixtureEvents("escrow").map((event) => ({ ...event })) as RawEvent[];
  env.chain.latestLedger = 7010;
  const ingestor = env.make();
  await ingestor.tick();
  assert.deepEqual(await ingestor.events(), loadFixtureEvents("escrow"));
});

test("resumes after a restart from the persisted cursor without duplicates", async () => {
  const dir = mkdtempSync(join(tmpdir(), "forge-ingest-"));
  try {
    const path = join(dir, "state.json");
    const env = build({ pageSize: 3 });
    env.chain.events = rehome("escrow", 100);
    const all = [...env.chain.events];
    env.chain.events = all.slice(0, 20);
    env.chain.latestLedger = 119;

    const first = env.make(new FileIngestionStore(path));
    await first.tick();
    assert.equal((await first.events()).length, 20);
    assert.ok(existsSync(path));
    assert.ok(!existsSync(`${path}.tmp`), "atomic write must not leave a temp file");

    // "Restart": brand-new store and ingestor over the same file.
    env.chain.events = all;
    env.chain.latestLedger = 100 + all.length + 3;
    env.chain.requests = [];
    const second = env.make(new FileIngestionStore(path));
    const result = await second.tick();

    assert.equal(env.chain.requests[0].cursor, "119-0", "must resume from the stored cursor");
    assert.equal(env.chain.requests[0].startLedger, undefined);
    assert.equal(result.eventsIngested, all.length - 20);
    assert.deepEqual(
      (await second.events()).map((event) => event.id),
      normalizeEvents(all).map((event) => event.id),
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("refuses to resume when the stored network or contract set differs", async () => {
  const env = build();
  env.chain.events = rehome("vesting", 10);
  env.chain.latestLedger = 20;
  await env.make(env.store).tick();

  const wrongNetwork = createIngestor({
    rpc: env.chain,
    store: env.store,
    network: "Public Global Stellar Network ; September 2015",
    contractIds: ["CVESTING"],
    startLedger: 1,
  });
  await assert.rejects(wrongNetwork.tick(), IngestionFatalError);

  const wrongContracts = createIngestor({
    rpc: env.chain,
    store: env.store,
    network: NETWORK,
    contractIds: ["COTHER"],
    startLedger: 1,
  });
  await assert.rejects(wrongContracts.tick(), /contract set mismatch/);
});

test("a corrupt state file fails closed instead of restarting from scratch", async () => {
  const dir = mkdtempSync(join(tmpdir(), "forge-ingest-"));
  try {
    const path = join(dir, "state.json");
    writeFileSync(path, "{not json");
    const env = build();
    env.chain.events = rehome("vesting", 10);
    env.chain.latestLedger = 20;
    await assert.rejects(env.make(new FileIngestionStore(path)).tick());
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("detects a reorg, rolls back to the common ancestor and replays the new branch", async () => {
  const env = build({ pageSize: 4 });
  env.chain.events = rehome("escrow", 100);
  env.chain.latestLedger = 160;
  const ingestor = env.make(env.store);
  await ingestor.tick();
  const before = await ingestor.events();
  assert.equal(before.length, env.chain.events.length);

  // Ledgers 120+ are replaced: different hashes and different events.
  env.chain.reorgFrom(120, "b");
  env.chain.events = env.chain.events.map((event) =>
    event.ledger >= 120
      ? { ...event, transactionHash: `reorged-${event.ledger}`, id: `${event.ledger}-1`, eventIndex: 1, pagingToken: `${event.ledger}-1` }
      : event,
  );
  env.chain.latestLedger = 165;

  const result = await ingestor.tick();
  assert.ok(result.reorg, "reorg must be reported");
  assert.ok(result.reorg.toLedger < 120, "rollback target must be before the fork");
  assert.ok(result.reorg.eventsRolledBack > 0);

  const after = await ingestor.events();
  assert.deepEqual(after, normalizeEvents(env.chain.events));
  assert.ok(after.every((event) => event.ledger < 120 || event.transactionHash.startsWith("reorged-")));
  assert.equal(new Set(after.map((event) => event.id)).size, after.length, "no duplicates after replay");

  const metrics = ingestor.metrics();
  assert.equal(metrics.reorgsDetected, 1);
  assert.equal(metrics.eventsRolledBack, result.reorg.eventsRolledBack);
  assert.equal(env.alerts.filter((alert) => alert.kind === "reorg").length, 1);

  // A further pass with nothing changed must not report another reorg.
  const quiet = await ingestor.tick();
  assert.equal(quiet.reorg, undefined);
  assert.equal(quiet.eventsIngested, 0);
});

test("a rewind of the chain tip is treated as a reorg", async () => {
  const env = build();
  env.chain.events = rehome("escrow", 100);
  env.chain.latestLedger = 160;
  const ingestor = env.make();
  await ingestor.tick();

  env.chain.reorgFrom(150, "b");
  const result = await ingestor.tick();
  assert.ok(result.reorg);
  assert.equal(ingestor.metrics().completedLedger, 160);
});

test("a reorg deeper than the confirmation window halts ingestion with a critical alert", async () => {
  const env = build();
  env.chain.events = rehome("escrow", 100);
  env.chain.latestLedger = 160;
  const ingestor = env.make();
  await ingestor.tick();

  env.chain.reorgFrom(1, "b");
  await assert.rejects(ingestor.tick(), IngestionFatalError);
  const alert = env.alerts.find((entry) => entry.kind === "reorg_too_deep");
  assert.equal(alert?.severity, "critical");
  // State is untouched: nothing was rolled back or overwritten.
  assert.equal((await ingestor.events()).length, env.chain.events.length);
});

test("run loop backs off on RPC errors, alerts, recovers and stops on abort", async () => {
  const env = build();
  env.chain.events = rehome("vesting", 10);
  env.chain.latestLedger = 30;
  env.chain.failNext = 3;
  const sleeps: number[] = [];
  const controller = new AbortController();
  const ingestor = createIngestor({
    rpc: env.chain,
    store: env.store,
    network: NETWORK,
    contractIds: ["CVESTING"],
    startLedger: 1,
    pollIntervalMs: 100,
    maxBackoffMs: 350,
    errorAlertThreshold: 3,
    onAlert: (alert) => env.alerts.push(alert),
    sleep: async (ms) => {
      sleeps.push(ms);
      if (sleeps.length >= 5) {
        controller.abort();
      }
    },
  });

  await ingestor.start(controller.signal);

  assert.deepEqual(sleeps.slice(0, 3), [100, 200, 350], "exponential backoff capped at the maximum");
  assert.equal(sleeps[3], 100, "back to the poll interval once healthy");
  assert.equal(env.alerts.filter((alert) => alert.kind === "consecutive_errors").length, 1);
  const metrics = ingestor.metrics();
  assert.equal(metrics.errors, 3);
  assert.equal(metrics.consecutiveErrors, 0);
  assert.equal((await ingestor.events()).length, 2);
});

test("lag alert fires once during a backfill and re-arms after catching up", async () => {
  const env = build({ pageSize: 5 });
  env.chain.events = rehome("escrow", 100);
  env.chain.latestLedger = 1_000;
  const lags: number[] = [];
  const ingestor = createIngestor({
    rpc: env.chain,
    store: env.store,
    network: NETWORK,
    contractIds: ["CESCROW"],
    startLedger: 1,
    pageSize: 5,
    lagAlertLedgers: 50,
    onAlert: (alert) => env.alerts.push(alert),
    onMetrics: (metrics) => lags.push(metrics.lagLedgers),
  });

  await ingestor.tick();
  assert.ok(Math.max(...lags) > 50, "backfill must report lag above the threshold");
  assert.equal(lags.at(-1), 0, "fully caught up at the end of the pass");
  assert.equal(env.alerts.filter((alert) => alert.kind === "lag").length, 1);

  env.chain.latestLedger = 1_010;
  await ingestor.tick();
  assert.equal(env.alerts.filter((alert) => alert.kind === "lag").length, 1, "no repeat once caught up");
});

test("maps raw RPC events and adapts an rpc.Server-like object", async () => {
  const mapped = mapRpcEvent({
    id: "0000000000012345-0000000002",
    txHash: "abc",
    topic: [{ toXDR: () => "AAAADwAAAARtaW50" }],
    value: { toXDR: () => "AAAAAQ==" },
  }) as Record<string, unknown>;
  assert.equal(mapped.transactionHash, "abc");
  assert.equal(mapped.txHash, undefined);
  assert.deepEqual(mapped.topic, ["AAAADwAAAARtaW50"]);
  assert.equal(mapped.value, "AAAAAQ==");
  assert.equal(mapped.eventIndex, 2);
  assert.equal(mapped.pagingToken, "0000000000012345-0000000002");

  const calls: unknown[] = [];
  const server: RpcServerLike = {
    async getEvents(request) {
      calls.push(request);
      return { events: [], latestLedger: 9 };
    },
    async getLedgers({ startLedger }) {
      return { ledgers: [{ sequence: startLedger, hash: `h${startLedger}` }] };
    },
  };
  const source = createRpcIngestionSource(server);
  await source.getEvents({ startLedger: 5, limit: 10, contractIds: ["C1"] });
  await source.getEvents({ cursor: "tok", limit: 10, contractIds: ["C1"] });
  assert.deepEqual(calls[0], {
    startLedger: 5,
    limit: 10,
    filters: [{ type: "contract", contractIds: ["C1"] }],
  });
  assert.deepEqual(calls[1], {
    cursor: "tok",
    limit: 10,
    filters: [{ type: "contract", contractIds: ["C1"] }],
  });
  assert.equal(await source.getLedgerHash(7), "h7");
});

test("renders Prometheus metrics", () => {
  const text = renderPrometheusMetrics({
    eventsIngested: 3,
    pagesFetched: 2,
    reorgsDetected: 1,
    eventsRolledBack: 4,
    errors: 0,
    consecutiveErrors: 0,
    completedLedger: 10,
    latestLedger: 12,
    lagLedgers: 2,
    lastSuccessAt: 99,
  });
  assert.match(text, /# TYPE soroban_forge_indexer_reorgs_total counter\nsoroban_forge_indexer_reorgs_total 1\n/);
  assert.match(text, /soroban_forge_indexer_lag_ledgers 2\n/);
});
