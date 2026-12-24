# Contract Upgrade and Migration Framework

All six Soroban Forge contracts expose the same upgrade interface:

- `initialize_upgrade_admin(admin)` records the immutable upgrade administrator
  and initializes the storage schema at version `1`.
- `storage_version()` reports the current schema version, or `0` before setup.
- `upgrade(admin, wasm_hash, target_version)` authenticates the administrator,
  runs every migration from the current version to the requested version in
  ascending order, updates the current contract WASM, and returns atomically.

## Deployment and authority

The administrator address must authorize `initialize_upgrade_admin`. Include
that call in the deployment transaction before the contract is exposed or used.
The framework intentionally does not infer an administrator from a permissionless
first call, from a contract's unrelated business roles, or from the caller of an
upgrade. The recorded administrator is immutable. A second initialization is
rejected with `AlreadyInitialized`; loss of the admin key means the instance
cannot be upgraded.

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

Migration writes, version updates, and `update_current_contract_wasm` occur in
one Soroban invocation. If any migration or the WASM update fails, return the
error and Soroban rolls back the invocation, including all earlier migration
writes and version increments. Migration functions must therefore return errors
instead of swallowing failures, and should avoid relying on external effects
that are not part of Soroban transaction rollback.

## Release checklist

1. Add a migration function for each new schema transition in the contract's
   `src/migrations.rs`.
2. Keep migration functions ordered by the source version and make each step
   safe to run only once, through the version gate.
3. Test successful multi-step upgrades and a failure after at least one prior
   migration write; assert that both data and schema version roll back.
4. Build and hash the new WASM, then call `upgrade` with the administrator,
   hash, and new schema version.
5. Confirm `storage_version()` and validate representative migrated records.

The shared migration runner tests in `soroban-forge-shared-utils` exercise
ordered steps, bounded version jumps, and rollback on a failing step.
