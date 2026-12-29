# Contract Upgrade and Migration Framework

All five externally administered contracts expose the same upgrade interface:

- Contract deployment supplies the immutable upgrade administrator as a
  constructor argument and initializes the storage schema at version `1`.
- `storage_version()` reports the current schema version, or `0` before setup.
- `upgrade(admin, wasm_hash, target_version)` authenticates the administrator,
  schedules the target version, and updates the contract WASM.
- `migrate(admin)` runs the migrations compiled into the upgraded code.
- `pending_upgrade()` reports the target version while a migration is awaited.
- `cancel_upgrade(admin)` abandons a pending migration.

The multi-sig wallet uses its owner set and configured threshold for `upgrade`,
`migrate` and `cancel_upgrade`; it has no single upgrade administrator. Its
constructor takes `owners` and `threshold`. Passing an empty owner list with
threshold `0` defers setup to `initialize`, which the first caller controls, so
do that only when both calls run in one transaction.

## Deployment and authority

The administrator address is supplied to the contract constructor atomically
with deployment, and must sign it, so deploy from the administrator account.
Deployment tooling must pass it; a separate permissionless
`initialize_upgrade_admin` entrypoint is not available. The recorded
administrator is immutable; loss of the admin key means the instance cannot be
upgraded.

Contracts already deployed without an upgrade administrator cannot securely
retrofit one through a later permissionless initialization call: whoever calls
first could claim the role. Do not initialize an already-public legacy
deployment. Deploy a new instance and initialize its administrator as part of
deployment, or use an independently established trusted authority to coordinate
any migration to the new framework.

## Versioned storage keys

Framework metadata uses a separate two-part instance-storage key namespace:

```text
("forge_upgrade_v1", "admin")
("forge_upgrade_v1", "schema_version")
("forge_upgrade_v1", "pending_target")
```

This keeps framework state separate from each contract's existing `DataKey`
variants. Migration-owned data should likewise use a dedicated namespaced key
whose name includes its schema family/version; do not reinterpret existing
`DataKey` variants or change their encoded discriminants. Keep compatible old
records readable, and migrate records before removing legacy read paths.

Each contract has a `src/migrations.rs` registry. A step numbered `N` migrates
schema `N` to `N + 1`; the upgrade runner invokes steps in order and advances
the recorded version after each successful step. The initial `1 -> 2` step
preserves current record layouts. Add explicit step logic and the next registry
arm whenever a contract's stored schema changes. An unknown step fails the
upgrade instead of silently advancing the version.

At most 32 sequential steps may run in one call. Larger upgrades should be
split into staged upgrades. To upgrade code without changing storage schema,
pass the existing schema version as `target_version`.

## Rollback behavior

Upgrade and migration are intentionally two invocations:

1. The old code validates authorization, records a pending target version, and
   schedules the new executable.
2. After the upgrade invocation commits, code in the new WASM executes
   `migrate` and runs migrations known only to that new code.

Between calls, `storage_version()` remains old and `pending_upgrade()`
returns the target. The executable may already be new, so deployments should pause
calls that depend on the target schema and complete migration promptly.

Each migration invocation is atomic. If a step fails, Soroban rolls back that
invocation's migration writes and version increments; the pending target
remains so the failure can be investigated and retried, or abandoned with
`cancel_upgrade`. Cancelling keeps the new code; to go back, call `upgrade` with
the previous WASM hash and the unchanged storage version. An upgrade that has not yet been
migrated must not be treated as complete from the storage-version perspective.

## Release checklist

1. Add a migration function for each new schema transition in the contract's
   `src/migrations.rs`.
2. Keep migration functions ordered by the source version and make each step
   safe to run only once, through the version gate.
3. Test successful multi-step upgrades and a failure after at least one prior
   migration write; assert that both data and schema version roll back.
4. Build and hash the new WASM, then call `upgrade` with the administrator,
   hash, and new schema version.
5. Call `migrate`, which also clears the pending target when the schema version
   is unchanged.
6. Confirm `storage_version()` and validate representative migrated records.

The shared migration runner tests in `soroban-forge-shared-utils` exercise
ordered steps, bounded version jumps, and rollback on a failing step.
`crates/composition-tests/src/wasm_upgrade.rs` upgrades the compiled escrow to a
second WASM (`crates/upgrade-fixture`) whose migrations the escrow does not have.
