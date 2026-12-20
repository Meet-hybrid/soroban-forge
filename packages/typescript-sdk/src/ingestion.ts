import {
  normalizeEvents,
  parseIndexerCheckpoint,
  INDEXER_CHECKPOINT_SCHEMA_VERSION,
  type ContractEventRecord,
  type IndexerCursor,
} from "./indexer.js";

/**
 * Real-time event ingestion with reorg handling.
 *
 * The ingestor polls a Soroban RPC `getEvents` source with cursor pagination,
 * normalizes events with the same code path as fixture mode, and persists
 * ingestion state so a restart resumes where it stopped. Ledger hashes of
 * recently ingested ledgers are retained; when the RPC reports a different
 * hash for one of them, the ingestor rolls back to the newest ledger that still
 * matches and replays from there. Replay is idempotent because normalized event
 * ids are deduplicated.
 */

export interface RpcEventsRequest {
  /** Used for the first page, or after a rollback. Mutually exclusive with `cursor`. */
  startLedger?: number;
  /** Paging token of the last ingested event. */
  cursor?: string;
  limit: number;
  contractIds: string[];
}

export interface RpcEventsPage {
  /** Raw RPC events (or fixture-shaped events). */
  events: ReadonlyArray<unknown>;
  /** Cursor to continue after this page. */
  cursor?: string;
  /** Latest ledger the RPC has closed. */
  latestLedger: number;
}

export interface IngestionRpc {
  getEvents(request: RpcEventsRequest): Promise<RpcEventsPage>;
  /** Hash of a closed ledger, or `undefined` when the RPC cannot supply it. */
  getLedgerHash(sequence: number): Promise<string | undefined>;
}

export interface LedgerMark {
  sequence: number;
  hash: string;
}

export interface IngestionMeta {
  schemaVersion: number;
  network: string;
  contractIds: string[];
  /** Position of the last ingested event. Cleared by a rollback. */
  cursor?: IndexerCursor;
  /** Every ledger up to and including this one has been fully ingested. */
  completedLedger?: number;
  /** Recent ledger hashes, ascending, used to detect reorgs. */
  ledgers: LedgerMark[];
}

export interface IngestionStore {
  load(): Promise<IngestionMeta | undefined>;
  /** Append events (idempotent by id) and replace the meta atomically. */
  commit(events: ContractEventRecord[], meta: IngestionMeta): Promise<void>;
  /** Delete events after `toLedger` and replace the meta atomically. Returns the number removed. */
  rollback(toLedger: number, meta: IngestionMeta): Promise<number>;
  events(): Promise<ContractEventRecord[]>;
}

export type IngestionAlertKind =
  | "reorg"
  | "reorg_too_deep"
  | "lag"
  | "consecutive_errors";

export interface IngestionAlert {
  kind: IngestionAlertKind;
  severity: "warning" | "critical";
  message: string;
  details: Record<string, unknown>;
}

export interface IngestionMetrics {
  eventsIngested: number;
  pagesFetched: number;
  reorgsDetected: number;
  eventsRolledBack: number;
  errors: number;
  consecutiveErrors: number;
  completedLedger: number;
  latestLedger: number;
  lagLedgers: number;
  /** Epoch milliseconds of the last successful pass, 0 if none yet. */
  lastSuccessAt: number;
}

export interface IngestorOptions {
  rpc: IngestionRpc;
  store: IngestionStore;
  network: string;
  contractIds: ReadonlyArray<string>;
  /** First ledger to ingest on a fresh store. */
  startLedger: number;
  pageSize?: number;
  /** How many recent ledger hashes to retain; also the deepest reorg that can be repaired. */
  confirmationWindow?: number;
  pollIntervalMs?: number;
  maxBackoffMs?: number;
  /** Raise a `lag` alert when the RPC is this many ledgers ahead. */
  lagAlertLedgers?: number;
  /** Raise a `consecutive_errors` alert at this many failed passes in a row. */
  errorAlertThreshold?: number;
  onAlert?: (alert: IngestionAlert) => void;
  onMetrics?: (metrics: IngestionMetrics) => void;
  /** Injectable for tests. */
  sleep?: (ms: number, signal?: AbortSignal) => Promise<void>;
  now?: () => number;
}

export interface TickResult {
  eventsIngested: number;
  pages: number;
  reorg?: { fromLedger: number; toLedger: number; eventsRolledBack: number };
  caughtUp: boolean;
}

/** Raised when ingestion cannot safely continue; the run loop stops. */
export class IngestionFatalError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "IngestionFatalError";
  }
}

function canonicalIds(ids: ReadonlyArray<string>): string[] {
  if (ids.length === 0) {
    throw new IngestionFatalError("contractIds must contain at least one contract ID");
  }
  return Array.from(new Set(ids.map((id) => id.trim()))).sort();
}

function validateMeta(
  meta: IngestionMeta,
  network: string,
  contractIds: string[],
): IngestionMeta {
  const fail = (reason: string) =>
    new IngestionFatalError(
      `Invalid ingestion state: ${reason}. Refusing to resume. Deliberately discard the stored state and rebuild from the required starting ledger, or restore the matching configuration.`,
    );
  if (meta.schemaVersion !== INDEXER_CHECKPOINT_SCHEMA_VERSION) {
    throw fail(`schema version ${String(meta.schemaVersion)} is unsupported`);
  }
  if (meta.network !== network) {
    throw fail(`network mismatch (stored: '${meta.network}', configured: '${network}')`);
  }
  const stored = canonicalIds(meta.contractIds ?? []);
  if (stored.length !== contractIds.length || stored.some((id, i) => id !== contractIds[i])) {
    throw fail(
      `contract set mismatch (stored: [${stored.join(", ")}], configured: [${contractIds.join(", ")}])`,
    );
  }
  if (
    meta.completedLedger !== undefined &&
    (!Number.isSafeInteger(meta.completedLedger) || meta.completedLedger < 0)
  ) {
    throw fail("completedLedger is malformed");
  }
  if (
    !Array.isArray(meta.ledgers) ||
    meta.ledgers.some(
      (mark) =>
        !Number.isSafeInteger(mark?.sequence) ||
        typeof mark?.hash !== "string" ||
        mark.hash.length === 0,
    )
  ) {
    throw fail("ledger hashes are malformed");
  }
  if (meta.cursor !== undefined) {
    // Reuse the checkpoint validator so cursors are checked the same way everywhere.
    parseIndexerCheckpoint(
      JSON.stringify({
        schemaVersion: INDEXER_CHECKPOINT_SCHEMA_VERSION,
        network,
        contractIds,
        cursor: meta.cursor,
      }),
      { network, contractIds },
    );
  }
  return meta;
}

function sortedMarks(marks: LedgerMark[]): LedgerMark[] {
  const bySequence = new Map<number, string>();
  for (const mark of marks) {
    bySequence.set(mark.sequence, mark.hash);
  }
  return Array.from(bySequence, ([sequence, hash]) => ({ sequence, hash })).sort(
    (a, b) => a.sequence - b.sequence,
  );
}

/** Fields persisted per event. Decoded fields are re-derived on read, so state stays JSON-safe. */
type StoredEvent = Omit<
  ContractEventRecord,
  "decodedTopic" | "decodedValue" | "eventType" | "entityId"
>;

function toStored(record: ContractEventRecord): StoredEvent {
  const { decodedTopic, decodedValue, eventType, entityId, ...raw } = record;
  void decodedTopic;
  void decodedValue;
  void eventType;
  void entityId;
  return raw;
}

export class MemoryIngestionStore implements IngestionStore {
  protected meta: IngestionMeta | undefined;
  protected stored: StoredEvent[] = [];

  async load(): Promise<IngestionMeta | undefined> {
    return this.meta === undefined ? undefined : structuredClone(this.meta);
  }

  async commit(events: ContractEventRecord[], meta: IngestionMeta): Promise<void> {
    const seen = new Set(this.stored.map((event) => event.id));
    for (const event of events) {
      if (!seen.has(event.id)) {
        seen.add(event.id);
        this.stored.push(toStored(event));
      }
    }
    this.meta = structuredClone(meta);
  }

  async rollback(toLedger: number, meta: IngestionMeta): Promise<number> {
    const before = this.stored.length;
    this.stored = this.stored.filter((event) => event.ledger <= toLedger);
    this.meta = structuredClone(meta);
    return before - this.stored.length;
  }

  async events(): Promise<ContractEventRecord[]> {
    return normalizeEvents(this.stored);
  }
}

interface NodeFs {
  existsSync(path: string): boolean;
  readFileSync(path: string, encoding: string): string;
  openSync(path: string, flags: string): number;
  writeSync(fd: number, data: string): number;
  fsyncSync(fd: number): void;
  closeSync(fd: number): void;
  renameSync(from: string, to: string): void;
}

function nodeFs(): NodeFs {
  const proc = (
    globalThis as { process?: { getBuiltinModule?: (name: string) => unknown } }
  ).process;
  if (!proc?.getBuiltinModule) {
    throw new Error("FileIngestionStore requires Node.js 22 or newer.");
  }
  return proc.getBuiltinModule("node:fs") as NodeFs;
}

/**
 * JSON file store. Each commit writes a temp file, fsyncs it and renames it over
 * the target, so a crash leaves either the old or the new state, never a torn one.
 */
export class FileIngestionStore extends MemoryIngestionStore {
  private loaded = false;

  constructor(private readonly path: string) {
    super();
  }

  private ensureLoaded(): void {
    if (this.loaded) {
      return;
    }
    const fs = nodeFs();
    if (fs.existsSync(this.path)) {
      // A corrupt file throws here on purpose: never silently restart from scratch.
      const parsed = JSON.parse(fs.readFileSync(this.path, "utf8")) as {
        meta?: IngestionMeta;
        events?: StoredEvent[];
      };
      if (!parsed || typeof parsed !== "object" || !Array.isArray(parsed.events)) {
        throw new IngestionFatalError(`Ingestion state file '${this.path}' is corrupt.`);
      }
      this.meta = parsed.meta;
      this.stored = parsed.events;
    }
    this.loaded = true;
  }

  private persist(): void {
    const fs = nodeFs();
    const tmp = `${this.path}.tmp`;
    const fd = fs.openSync(tmp, "w");
    try {
      fs.writeSync(fd, JSON.stringify({ meta: this.meta, events: this.stored }));
      fs.fsyncSync(fd);
    } finally {
      fs.closeSync(fd);
    }
    fs.renameSync(tmp, this.path);
  }

  override async load(): Promise<IngestionMeta | undefined> {
    this.ensureLoaded();
    return super.load();
  }

  override async commit(events: ContractEventRecord[], meta: IngestionMeta): Promise<void> {
    this.ensureLoaded();
    await super.commit(events, meta);
    this.persist();
  }

  override async rollback(toLedger: number, meta: IngestionMeta): Promise<number> {
    this.ensureLoaded();
    const removed = await super.rollback(toLedger, meta);
    this.persist();
    return removed;
  }

  override async events(): Promise<ContractEventRecord[]> {
    this.ensureLoaded();
    return super.events();
  }
}

function toBase64(value: unknown): unknown {
  const maybe = value as { toXDR?: (format: string) => string } | null;
  return maybe && typeof maybe.toXDR === "function" ? maybe.toXDR("base64") : value;
}

/**
 * Map a raw RPC event onto the record shape `normalizeEvents` expects: RPC calls the
 * transaction hash `txHash`, and the SDK client returns topics and values as ScVal objects.
 */
export function mapRpcEvent(raw: unknown): unknown {
  const event = { ...(raw as Record<string, unknown>) };
  if (event.transactionHash === undefined && event.txHash !== undefined) {
    event.transactionHash = event.txHash;
  }
  delete event.txHash;
  if (Array.isArray(event.topic)) {
    event.topic = event.topic.map(toBase64);
  }
  if (event.value !== undefined) {
    event.value = toBase64(event.value);
  }
  if (event.eventIndex === undefined && typeof event.id === "string") {
    const suffix = Number(event.id.split("-").pop());
    if (Number.isSafeInteger(suffix)) {
      event.eventIndex = suffix;
    }
  }
  if (event.pagingToken === undefined && typeof event.id === "string") {
    event.pagingToken = event.id;
  }
  return event;
}

/** Structural subset of `rpc.Server` from `@stellar/stellar-sdk`, so no import is needed. */
export interface RpcServerLike {
  getEvents(request: {
    startLedger?: number;
    cursor?: string;
    limit?: number;
    filters: Array<{ type: "contract"; contractIds: string[] }>;
  }): Promise<{ events: ReadonlyArray<unknown>; cursor?: string; latestLedger: number }>;
  getLedgers(request: {
    startLedger: number;
    pagination: { limit: number };
  }): Promise<{ ledgers: ReadonlyArray<{ sequence: number; hash: string }> }>;
}

export function createRpcIngestionSource(server: RpcServerLike): IngestionRpc {
  return {
    async getEvents(request) {
      const page = await server.getEvents({
        ...(request.cursor === undefined
          ? { startLedger: request.startLedger }
          : { cursor: request.cursor }),
        limit: request.limit,
        filters: [{ type: "contract", contractIds: request.contractIds }],
      });
      return {
        events: page.events.map(mapRpcEvent),
        ...(page.cursor === undefined ? {} : { cursor: page.cursor }),
        latestLedger: page.latestLedger,
      };
    },
    async getLedgerHash(sequence) {
      const result = await server.getLedgers({
        startLedger: sequence,
        pagination: { limit: 1 },
      });
      const ledger = result.ledgers.find((entry) => entry.sequence === sequence);
      return ledger?.hash;
    },
  };
}

/** Prometheus text exposition for `IngestionMetrics`. */
export function renderPrometheusMetrics(
  metrics: IngestionMetrics,
  prefix = "soroban_forge_indexer",
): string {
  const rows: Array<[string, string, number]> = [
    ["events_ingested_total", "counter", metrics.eventsIngested],
    ["pages_fetched_total", "counter", metrics.pagesFetched],
    ["reorgs_total", "counter", metrics.reorgsDetected],
    ["events_rolled_back_total", "counter", metrics.eventsRolledBack],
    ["errors_total", "counter", metrics.errors],
    ["consecutive_errors", "gauge", metrics.consecutiveErrors],
    ["completed_ledger", "gauge", metrics.completedLedger],
    ["latest_ledger", "gauge", metrics.latestLedger],
    ["lag_ledgers", "gauge", metrics.lagLedgers],
    ["last_success_timestamp_ms", "gauge", metrics.lastSuccessAt],
  ];
  return (
    rows
      .map(([name, type, value]) => `# TYPE ${prefix}_${name} ${type}\n${prefix}_${name} ${value}`)
      .join("\n") + "\n"
  );
}

function abortableSleep(ms: number, signal?: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    if (signal?.aborted) {
      resolve();
      return;
    }
    const timer = setTimeout(done, ms);
    function done() {
      clearTimeout(timer);
      signal?.removeEventListener("abort", done);
      resolve();
    }
    signal?.addEventListener("abort", done, { once: true });
  });
}

export function createIngestor(options: IngestorOptions) {
  const pageSize = options.pageSize ?? 200;
  const window = options.confirmationWindow ?? 64;
  const pollIntervalMs = options.pollIntervalMs ?? 5_000;
  const maxBackoffMs = options.maxBackoffMs ?? 60_000;
  const lagAlertLedgers = options.lagAlertLedgers ?? 100;
  const errorAlertThreshold = options.errorAlertThreshold ?? 3;
  const sleep = options.sleep ?? abortableSleep;
  const now = options.now ?? Date.now;
  const contractIds = canonicalIds(options.contractIds);
  const { rpc, store } = options;

  if (!Number.isSafeInteger(options.startLedger) || options.startLedger < 1) {
    throw new IngestionFatalError("startLedger must be a positive integer");
  }
  if (!Number.isSafeInteger(pageSize) || pageSize < 1 || !Number.isSafeInteger(window) || window < 1) {
    throw new IngestionFatalError("pageSize and confirmationWindow must be positive integers");
  }

  let meta: IngestionMeta | undefined;
  let lagAlerted = false;
  const counters: IngestionMetrics = {
    eventsIngested: 0,
    pagesFetched: 0,
    reorgsDetected: 0,
    eventsRolledBack: 0,
    errors: 0,
    consecutiveErrors: 0,
    completedLedger: 0,
    latestLedger: 0,
    lagLedgers: 0,
    lastSuccessAt: 0,
  };

  const alert = (value: IngestionAlert) => options.onAlert?.(value);
  const publish = () => options.onMetrics?.({ ...counters });

  async function ensureMeta(): Promise<IngestionMeta> {
    if (meta) {
      return meta;
    }
    const stored = await store.load();
    meta = stored
      ? validateMeta(stored, options.network, contractIds)
      : {
          schemaVersion: INDEXER_CHECKPOINT_SCHEMA_VERSION,
          network: options.network,
          contractIds,
          ledgers: [],
        };
    counters.completedLedger = meta.completedLedger ?? 0;
    return meta;
  }

  /** Returns the rollback summary if a reorg was found and repaired. */
  async function checkReorg(current: IngestionMeta): Promise<TickResult["reorg"]> {
    const marks = current.ledgers;
    const tip = marks[marks.length - 1];
    if (!tip || (await rpc.getLedgerHash(tip.sequence)) === tip.hash) {
      return undefined;
    }

    let ancestor: LedgerMark | undefined;
    for (let i = marks.length - 2; i >= 0; i -= 1) {
      if ((await rpc.getLedgerHash(marks[i].sequence)) === marks[i].hash) {
        ancestor = marks[i];
        break;
      }
    }

    counters.reorgsDetected += 1;
    if (!ancestor) {
      const message = `Reorg deeper than the ${window}-ledger confirmation window (tip ledger ${tip.sequence}); no common ancestor found. Ingestion halted.`;
      alert({
        kind: "reorg_too_deep",
        severity: "critical",
        message,
        details: { tipLedger: tip.sequence, window },
      });
      publish();
      throw new IngestionFatalError(message);
    }

    const next: IngestionMeta = {
      ...current,
      completedLedger: ancestor.sequence,
      ledgers: marks.filter((mark) => mark.sequence <= ancestor.sequence),
    };
    delete next.cursor;
    const removed = await store.rollback(ancestor.sequence, next);
    meta = next;
    counters.eventsRolledBack += removed;
    counters.completedLedger = ancestor.sequence;
    const summary = {
      fromLedger: tip.sequence,
      toLedger: ancestor.sequence,
      eventsRolledBack: removed,
    };
    alert({
      kind: "reorg",
      severity: "warning",
      message: `Reorg detected: rolled back ledgers ${ancestor.sequence + 1}..${tip.sequence} (${removed} events) and replaying.`,
      details: summary,
    });
    return summary;
  }

  async function tick(): Promise<TickResult> {
    let current = await ensureMeta();
    const result: TickResult = { eventsIngested: 0, pages: 0, caughtUp: false };

    const reorg = await checkReorg(current);
    if (reorg) {
      result.reorg = reorg;
      current = meta as IngestionMeta;
    }

    for (;;) {
      const request: RpcEventsRequest = { limit: pageSize, contractIds };
      if (current.cursor?.pagingToken !== undefined) {
        request.cursor = current.cursor.pagingToken;
      } else {
        // Re-read the last completed ledger rather than the next one: the RPC rejects a
        // start ledger beyond its tip, and duplicates are dropped by event id.
        request.startLedger = current.completedLedger ?? options.startLedger;
      }

      const page = await rpc.getEvents(request);
      counters.pagesFetched += 1;
      result.pages += 1;

      const records = normalizeEvents(page.events.map(mapRpcEvent));
      const full = page.events.length >= pageSize;
      const lastEvent = records[records.length - 1];
      const previousCompleted = current.completedLedger ?? 0;
      // A full page may stop mid-ledger, so only ledgers before the last event are certain.
      const completed = Math.max(
        previousCompleted,
        full && lastEvent ? lastEvent.ledger - 1 : page.latestLedger,
      );

      const wanted = new Set<number>([completed]);
      for (const record of records) {
        if (record.ledger <= completed) {
          wanted.add(record.ledger);
        }
      }
      const known = new Set(current.ledgers.map((mark) => mark.sequence));
      const fresh: LedgerMark[] = [];
      for (const sequence of Array.from(wanted).sort((a, b) => a - b)) {
        if (sequence < 1 || known.has(sequence)) {
          continue;
        }
        const hash = await rpc.getLedgerHash(sequence);
        if (hash !== undefined) {
          fresh.push({ sequence, hash });
        }
      }

      const next: IngestionMeta = {
        ...current,
        completedLedger: completed,
        ledgers: sortedMarks([...current.ledgers, ...fresh]).slice(-window),
      };
      if (lastEvent) {
        next.cursor = {
          ledger: lastEvent.ledger,
          eventIndex: lastEvent.eventIndex,
          pagingToken: page.cursor ?? lastEvent.pagingToken,
        };
      }

      await store.commit(records, next);
      meta = next;
      current = next;
      result.eventsIngested += records.length;
      counters.eventsIngested += records.length;
      counters.completedLedger = completed;
      counters.latestLedger = page.latestLedger;
      counters.lagLedgers = Math.max(0, page.latestLedger - completed);
      if (counters.lagLedgers > lagAlertLedgers && !lagAlerted) {
        lagAlerted = true;
        alert({
          kind: "lag",
          severity: "warning",
          message: `Indexer is ${counters.lagLedgers} ledgers behind the RPC.`,
          details: { lagLedgers: counters.lagLedgers, threshold: lagAlertLedgers },
        });
      } else if (counters.lagLedgers <= lagAlertLedgers) {
        lagAlerted = false;
      }
      publish();

      if (!full) {
        result.caughtUp = true;
        break;
      }
    }

    counters.consecutiveErrors = 0;
    counters.lastSuccessAt = now();
    publish();
    return result;
  }

  /** Run until `signal` aborts. Transient errors back off; fatal errors stop the loop. */
  async function start(signal?: AbortSignal): Promise<void> {
    while (!signal?.aborted) {
      let delay = pollIntervalMs;
      try {
        await tick();
      } catch (error) {
        if (error instanceof IngestionFatalError) {
          throw error;
        }
        counters.errors += 1;
        counters.consecutiveErrors += 1;
        if (counters.consecutiveErrors === errorAlertThreshold) {
          alert({
            kind: "consecutive_errors",
            severity: "critical",
            message: `Ingestion failed ${counters.consecutiveErrors} times in a row: ${
              error instanceof Error ? error.message : String(error)
            }`,
            details: { consecutiveErrors: counters.consecutiveErrors },
          });
        }
        delay = Math.min(maxBackoffMs, pollIntervalMs * 2 ** (counters.consecutiveErrors - 1));
        publish();
      }
      await sleep(delay, signal);
    }
  }

  return {
    tick,
    start,
    metrics: (): IngestionMetrics => ({ ...counters }),
    events: () => store.events(),
  };
}
