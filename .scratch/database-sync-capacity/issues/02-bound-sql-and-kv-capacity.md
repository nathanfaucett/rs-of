# 02: Bound SQL and KV capacity

**What to build:** Give service developers reproducible cost and capacity evidence for bound SQL and KV sessions using the public facades. See the [spec](../spec.md).

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent
Work status: resolved

- [x] Measure SQL and KV separately for initial exchange, unchanged data, one edit after history growth, and independent offline edits. Include tombstones, retained and wire bytes, peak memory, time, and stage size where used.
- [x] Use public session and native Storage tests. Exercise stores near and beyond the supported bound. Record the failed limit and verify continued local use and successful reconciliation after reconnect where within limits.
- [x] Publish how to reproduce the results and what the tested limits cover. Reuse the existing limit and publication checks.

## Comments

- Added `db/sql/tests/sync_capacity.rs`, `db/sql/examples/sync_capacity.rs`, `db/kv/tests/sync_capacity.rs`, `db/kv/examples/sync_capacity.rs`, and `services/storage-server/tests/database_sync_capacity.rs`.
- Extended `services/unified-server/examples/check-native-transfer.rs`, `tests/system/unified-join.mjs`, and `tests/system/README.md` with over-bound SQL/KV isolation and KV generation recovery checks.
- Published the `--release` tables, reproduction commands, and scope in `db/design.md`.
- Note: Automerge compresses saved chunks with `flate2` deflate, so near/over 1 MiB wire tests use 1,100–1,150 KiB and 1,600 KiB of 62-symbol pseudo-random ASCII text. `serve_pull` rejects over-budget exports with `SyncError::Engine` reporting either `"sync session payload size"` or `"sync state payload of"`.
- Verification: `ofdb-sql` `sync_capacity` (2/2), `ofdb-kv` `sync_capacity` (2/2), `storage-server` `database_sync_capacity` (1/1), both `--release` `sync_capacity` examples, and two-process `node tests/system/unified-join.mjs target/debug/unified-server --transfer` passed on Linux.
- Qualification limits: Linux dedicated Redb Replicas over in-process channels and two-Node local Unified Join; non-Linux compilation, browser WASM/IndexedDB memory, WAN latency, shared Redb hosts, and concurrent multi-Resource load are not qualified.
