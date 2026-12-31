# 06. Wire per-peer selective checkpoints and suppress echo sync across adapters

Status: ready-for-agent

Blocked by: #03, #04, #05

Spec: [Reliable, bounded, delta-first SQL synchronization](../spec.md)

## What to build

Cut over native Storage replication, Storage WebSocket SQL sync, `@ofsdk/storage-sync-client`, `@ofsdk/sql` (`directReplica`), and `@ofsdk/sdk` (`watchSqlSync`) to the new SQL sync protocol. Retain per-peer selective checkpoints on both Initiator and Responder roles, suppress echo sync rounds on remote-applied and metadata commits, and qualify end-to-end browser and multi-Device workflows.

## Acceptance checks

- [x] Cut over `services/storage-server` (native Iroh database streams and `/storage/sync/ws`), `packages/storage-sync-client`, `packages/sql` (`directReplica`), and `packages/sdk` (`watchSqlSync`) to the new SQL sync framing and protocol, rejecting legacy peers explicitly and consuming only the public `ofdb-sql` `Database` and `Client` facades.
- [x] Wire `Database::committed_invalidations` and retain per-peer `ChangeSubscription` / frontier checkpoints across sessions for **both** Initiator and Responder roles in native Storage replication, signed-in WebSocket sync (persisting replica/frontier bindings across browser reloads), and `directReplica` sessions. Map zero-change pending work to an empty selection so established idle rounds read 0 Automerge documents and transfer minimal control bytes.
- [x] Suppress outbound sync wakeups on `RemoteSync` and `LocalMetadata` commits in both `StorageReplicationRuntime` and `watchSqlSync`, and return/store the post-publication remote watermark on browser uploads so neither local uploads nor incoming remote changes schedule a redundant bounce-back sync session.
- [ ] Qualify end-to-end workflows with real-backend tests: two-Device native offline edit and convergence under exact Device Selection and revocation; Password Manager and Logger Chromium upload, cold restore, schema upgrade on a private copy, concurrent editing during sync, and split-envelope protection; and direct WebRTC browser peer sync without double full-DB transfers.
- [x] Update `db/design.md`, `services/storage-service/docs/sync-architecture.md`, `services/storage-server/REPLICATION.md`, `README.md`, and `openapi/storage.json` (plus generated Rust and TypeScript clients if HTTP/WS contracts changed) to reflect implemented behavior, with zero links to `.scratch` or `.tmp`.

## Scope and evidence

`services/storage-server`, `services/storage-service`, `packages/storage-sync-client`, `packages/sql`, `packages/sdk`, `openapi/`, and stable context docs own these changes. Preserve Resource `(User subject, Application)` namespace rules, Resource Grants, and exact Device Selection checks through batch publication. Current native replication passes `&mut None` on Responder streams, calls `Uuid::from_slice` on 51-byte physical `DocumentChangeKey`s, maps empty work to `SyncSelection::All`, bounces every received commit back to the sender, loses browser `established` state on reload, hardcodes `established: undefined` in `directReplica`, and samples pre-upload watermarks in `watchSqlSync`.

## Comments

### 2026-12-30: implementation result

Delivered: checks 1, 3, and 5. `openapi/storage.json` and generated clients are unchanged: no HTTP contract changed. The WebSocket envelope is now version 2. Also added: a native convergence test for a replica larger than 64 MiB, and a fix for autocommit reads that failed with `Conflict` while another commit landed.

Not met, check 2:

- Native replication retains per-peer checkpoints for both roles. They are in memory and reset on restart, policy change, or Selection change.
- Signed-in WebSocket sync persists only the destination binding, and `directReplica` retains no checkpoint. Their idle rounds compare digests of the full replica. Selective discovery there needs a Storage-side checkpoint with a stable browser peer identity.

Not met, check 4:

- No Chromium app test covers a schema upgrade or split-envelope protection. Those are covered by `ofdb-sql` tests only.
- No test measures direct WebRTC transfer size.
- The browser replica path holds at most 64 MiB per session. Convergence above 64 MiB is tested for native replication only.
- Rows received over direct sync reach Storage on `attachment.sync()` (Password Manager) or the next local write or attach.

Tests that fail the same way at base `9c4fbae7`:

- Password Manager `test:devices`: 6 of 15.
- Logger `test:sync`: the two File System tests for many small files and incremental revisions.
- `storage-server` test `storage_selection` (403, expected 200).
- `idp-service --features ofdb,local-private-keys` does not compile (`Uuid::new_v5`). This branch does not change that crate.

CRAP on the four changed crates exceeds the threshold in existing functions. `reconcile_replica` and `attach_and_sync`, which this ticket changes, are above 30 by complexity alone.

### 2026-12-30: checkpoints and browser qualification

Check 2 is met:

- Signed-in WebSocket sync and `directReplica` keep a checkpoint for each peer in IndexedDB. The WebSocket envelope is now version 3.
- A paged browser session moves a replica above 64 MiB. A peer sender waits for its reader, so a direct sync above a few MiB no longer closes the transport.
- Rows from direct sync count as local commits, so Storage sync uploads them with no manual step.

Limits:

- Native and Storage watermarks are in memory. After a restart, one full compare runs.
- `directReplica` compares persisted row digests, not a change log. An idle round loads no Automerge document.
- A multipart upload is not atomic. An interrupted upload leaves the earlier parts on the peer.

Check 4 stays open:

- Schema upgrade on a private copy and split-envelope protection now have Chromium tests in `@ofsdk/sql`, not in the apps. The apps have no migrations yet; SQL migrations tickets 02 and 03 add them.
- WebRTC transfer is measured for 8,192,000 data bytes: 8,310,430 bytes on the first round, about 390 idle, about 44,700 for one edited row.
- Password Manager `test:devices` fails 6 of 15, the same count as at base. Logger `test:sync` fails the File System test for many small files.
- `storage_selection` and the `idp-service` feature build still fail, as at base.
