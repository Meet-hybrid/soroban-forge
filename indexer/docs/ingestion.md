# Real-time event ingestion and reorg handling

`createIngestor` in `@soroban-forge/escrow-client` (`packages/typescript-sdk/src/ingestion.ts`)
follows the event streams of all six Soroban Forge contracts from a Soroban RPC
node. It reuses the same normalization as fixture mode, so ingested records have
exactly the schema in [event-schema.md](event-schema.md) and the fixtures in
`indexer/fixtures/`.

## How it works

1. **Stream.** Each pass calls `getEvents` with the configured contract IDs and
   cursor pagination (`pageSize`, default 200) until a page comes back short.
   The first page of a fresh store uses `startLedger`; every later page uses the
   stored paging token.
2. **Persist.** After each page the events, cursor, completed-ledger watermark
   and recent ledger hashes are committed together. `FileIngestionStore` writes a
   temp file, fsyncs it and renames it over the state file, so a crash leaves the
   old or the new state, never a partial one.
3. **Resume.** On start the stored state is loaded and its network, contract set,
   schema version and cursor are validated with the same rules as the SDK
   checkpoint (see "Checkpoints and recovery" in `event-schema.md`). A mismatch or
   corrupt file stops ingestion with `IngestionFatalError`; it never restarts from
   scratch silently.
4. **Detect reorgs.** The ingestor keeps the hashes of the last
   `confirmationWindow` ledgers (default 64). At the start of every pass it asks
   the RPC for the newest stored hash. If it differs, it walks back to the newest
   ledger whose hash still matches (the common ancestor).
5. **Roll back and replay.** Events after the ancestor are deleted, the cursor is
   cleared and ingestion replays from the ancestor. Replay is idempotent: event
   IDs are deduplicated. A reorg is reported through `onAlert` (`reorg`).
6. **Fail closed.** If no stored hash matches (the fork is deeper than
   `confirmationWindow`), the ingestor changes nothing, raises a `critical`
   `reorg_too_deep` alert and stops. Rebuild from a starting ledger, or raise
   `confirmationWindow` and restore a state file from before the fork.

A page that fills `pageSize` may end mid-ledger, so only ledgers before the last
event count as complete until a short page confirms the rest.

## Running it

```ts
import { rpc } from "@stellar/stellar-sdk";
import {
  FileIngestionStore,
  createIngestor,
  createRpcIngestionSource,
  renderPrometheusMetrics,
} from "@soroban-forge/escrow-client";

const server = new rpc.Server("https://soroban-testnet.stellar.org");
const abort = new AbortController();

const ingestor = createIngestor({
  rpc: createRpcIngestionSource(server),
  store: new FileIngestionStore("/var/lib/forge-indexer/state.json"),
  network: "Test SDF Network ; September 2015",
  contractIds: [/* the six deployed contract IDs */],
  startLedger: 1_500_000,
  onAlert: (alert) => console.error(JSON.stringify(alert)),
  onMetrics: (metrics) => latest = renderPrometheusMetrics(metrics),
});

process.on("SIGTERM", () => abort.abort());
await ingestor.start(abort.signal); // runs until aborted or a fatal error
```

`tick()` runs a single pass and is what the tests use. `start()` loops forever:
it sleeps `pollIntervalMs` (default 5 s) once caught up and backs off
exponentially up to `maxBackoffMs` (default 60 s) after RPC errors.

`createRpcIngestionSource` adapts an `rpc.Server` (it needs `getEvents` and
`getLedgers`). To use another backend, implement `IngestionRpc`
(`getEvents`, `getLedgerHash`). To use a database, implement `IngestionStore`
(`load`, `commit`, `rollback`, `events`); `commit` and `rollback` must each be one
transaction.

Choose `startLedger` no earlier than your RPC retention window. The RPC rejects
older ledgers and the error surfaces as a failed pass.

## Deployment

- Run a single ingestor per state file. Two writers to one file will corrupt
  your view of the chain.
- Put the state file on a persistent volume. Losing it means a rebuild from
  `startLedger`, which is safe but slow.
- Send `SIGTERM` to stop: abort the signal passed to `start()`. A pass that is
  in flight finishes its commit first.
- Pin `network` and `contractIds`. Changing either requires deliberately
  discarding the state file.
- Use an RPC provider with retention longer than your worst expected downtime.

## Monitoring

`metrics()` and `onMetrics` expose these values; `renderPrometheusMetrics` renders
them in Prometheus text format with the `soroban_forge_indexer_` prefix.

| Metric | Type | Meaning |
| --- | --- | --- |
| `events_ingested_total` | counter | Events committed |
| `pages_fetched_total` | counter | `getEvents` pages |
| `reorgs_total` | counter | Reorgs detected |
| `events_rolled_back_total` | counter | Events deleted by rollbacks |
| `errors_total` | counter | Failed passes |
| `consecutive_errors` | gauge | Failed passes since the last success |
| `completed_ledger` | gauge | Highest fully ingested ledger |
| `latest_ledger` | gauge | Latest ledger reported by the RPC |
| `lag_ledgers` | gauge | `latest_ledger - completed_ledger` |
| `last_success_timestamp_ms` | gauge | Time of the last good pass |

`onAlert` receives `{ kind, severity, message, details }`:

| Kind | Severity | When | Suggested response |
| --- | --- | --- | --- |
| `reorg` | warning | A reorg was rolled back | Page only if frequent |
| `reorg_too_deep` | critical | No common ancestor; ingestion stopped | Rebuild or restore state |
| `lag` | warning | `lag_ledgers` above `lagAlertLedgers` (default 100); fires once until it recovers | Check RPC health and throughput |
| `consecutive_errors` | critical | `errorAlertThreshold` (default 3) failed passes in a row | Check the RPC and network |

Alert on `time() - last_success_timestamp_ms / 1000` growing, which also catches a
process that has stopped entirely.
