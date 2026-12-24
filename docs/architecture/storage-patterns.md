# Architecture — Storage Patterns

- **Persistent storage**: Long-lived state keyed by `u64` or `Symbol`.
- **Temporary storage**: Transient state (e.g., pending transactions) keyed by `u64`.
- **Instance storage**: Contract configuration using `Instance` map.
- **TTL enforcement**: Every entry must define a TTL strategy.

Naming conventions:
- `ESCROW_<id>_DATA` for persistent entries
- `ESCROW_<id>_PARTIES` for party lists
- `("forge_upgrade_v1", "admin")` and
  `("forge_upgrade_v1", "schema_version")` for the shared upgrade metadata.

Schema changes use monotonically increasing versions. Keep versioned migration
data in a dedicated namespace and append contract `DataKey` variants rather
than changing the encoded meaning of existing keys. The ordered migration
runner and deployment requirements are described in the
[Contract Upgrade and Migration Framework](../contracts/upgrade-framework.md).

For operational TTL maintenance, alert thresholds, and archival recovery, see
[TTL Keeper Operations Runbook](../ops/ttl-keeper-runbook.md).
