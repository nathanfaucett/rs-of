# Database and Resource synchronization efficiency

Status: ready-for-agent

## Problem Statement

Users expect realtime synchronization to send only what changed and offline snapshot synchronization to finish quickly with low CPU, memory, and network cost. Today, production SQL and KV synchronization always run broad full-store discovery even when one Logical Row or one Generation changed. The underlying committed-change subscription retains full raw value blobs in memory, skips evicted commits, drops wakers on pending polls, and mismatches how storage backends and the native Storage runtime consume notifications.

Offline and reconnect paths amplify work further. SQL pull, browser reconciliation, and guarded publication export and re-decode entire database histories repeatedly (including under the live writer lock). SQL drops inventories past one frame, reconstructs full documents once per missing change, and re-scans the entire catalog per batch. KV re-loads, re-validates, and re-saves documents many times during incoming change import, exchanges full hash inventories in both directions without a digest check, and scans the entire store for candidate validation. Browser File System sync scans the full tree and opens a WebSocket per file on every round. Storage transports check authorization twice per received frame with mismatched frame caps, browser SQL sync retries without backoff, and Password Manager attaches duplicate commit watchers to the same vault.

## Solution

Make committed-change invalidation reliable, lightweight, and actually wired into production SQL and KV synchronization so established peers exchange only changed Logical Rows, changed KV keys, or required snapshots. Eliminate redundant full-history exports, re-imports, document reconstructions, and full-store scans across SQL, KV, and browser File System sync. Align Storage transport authorization checks, retry backoff, and frame limits with protocol limits, and remove duplicate vault commit subscriptions. Because the project is unreleased, break internal APIs and protocol versions cleanly with no compatibility shims or legacy paths.

## User Stories

1. As a User editing one SQL Logical Row on an established Replica, I want realtime sync to discover and transfer only that row's missing changes, so that unrelated tables and rows are neither scanned nor transmitted.
2. As a User editing one KV key on an established Replica, I want realtime sync to compare and transfer only that key's missing changes, so that unrelated keys are neither read nor transmitted.
3. As a User whose Device performs more than 128 local commits before a sync consumer reads them, I want the subscription to detect the gap and trigger broad reconciliation rather than silently skipping commits or stalling.
4. As a User waiting for realtime updates over a quiet connection, I want change notifications never to lose wakeups when polling returns pending, so that pending edits synchronize promptly without manual refresh.
5. As a User running a Node with limited memory, I want committed-change notifications to retain compact invalidation identities instead of full serialized blobs and historical change logs, so that large writes do not bloat process memory.
6. As a User on a Node running an in-memory, Redb, or IndexedDB backend, I want table drops and row mutations to emit consistent single-event invalidations, so that behavior does not vary by persistence engine.
7. As a User synchronizing through the native Storage runtime, I want a Resource sync worker to stay alive across idle periods and react to new commits without spinning the CPU on empty batches.
8. As a User restoring an offline SQL Replica through a Sync Server, I want the server to capture one snapshot and compute its revision once without rebuilding an intermediate database or re-exporting all history.
9. As a User reconciling an offline browser SQL Replica with Storage, I want revision checks and publication to avoid repeated full-database exports, especially while holding the destination writer lock.
10. As a User synchronizing a large SQL database whose row-change inventory exceeds one 1 MiB frame, I want inventories to span multiple frames instead of silently truncating and forcing snapshot fallbacks for remaining rows.
11. As a User synchronizing a SQL Logical Row with many missing incremental changes, I want the sender to reconstruct the row document once per row per batch instead of once per missing change ID.
12. As a User synchronizing a SQL Logical Row that has unchanged historical metadata (such as prior drop metadata), I want ordinary data edits to remain eligible for incremental change transfer rather than always falling back to full snapshots.
13. As a User synchronizing a database with many tables and indices, I want catalog validation to avoid repeatedly scanning unchanged catalog tables and comparing full raw catalog byte vectors on every batch.
14. As a User synchronizing KV Resources or File System metadata (which uses KV history), I want importing incremental changes to load, validate, and merge each document once instead of repeating full loads, history walks, and re-serializations.
15. As a User reconnecting a KV Replica with no new changes, I want peers to exchange compact head-digest manifests first and exchange inventories once per session, so that unchanged keys do not transmit full change-hash lists four times.
16. As a User validating incoming KV batches, I want candidate validation to read only touched keys instead of scanning the entire KV store before every batch.
17. As a User with a large browser File System synced to Storage, I want each sync round to open upload or download WebSocket sessions only for File Entries whose Content Revision actually differs or is missing locally, not for every unchanged file.
18. As a User synchronizing SQL over WebSocket or native peer streams, I want transport frame and session limits to match the protocol limits and avoid redundant per-frame authorization round-trips while still fencing revoked access before applies and sends.
19. As a User experiencing transient Storage errors in the browser, I want SQL sync to apply bounded exponential retry backoff instead of retrying immediately in a tight loop, and to avoid unnecessary token fetches and handshakes when steps share an authorized session.
20. As a User using a native Node with many peers and Resources, I want catalog wakeups and transient failures not to thrash configuration across every peer-and-Resource pair every 100 ms.
21. As a User editing items in Password Manager, I want each vault commit to trigger one cache invalidation and one UI refresh rather than two from duplicate commit subscriptions.
22. As a maintainer reading `db` design documentation, I want documented subscription semantics to match the implemented API so that future contributors do not build against obsolete contracts.

## Implementation Decisions

### 1. Revision-keyed invalidation subscriptions (no blob ring)
- Replace the blob-carrying event stream in the shared B-tree change signal and `ofdb-sync` facade with revision-keyed, invalidation-only subscriptions supporting:
  - A coalesced wakeup wait that preserves wakers reliably across polls.
  - Atomic selection of pending `ChangeWork` indexed by monotonic commit revision (never by `VecDeque` index), returning `All` on new subscriptions, clones, oversized commits, unknown keys, or ring eviction gaps.
  - Explicit watermark acknowledgement only after successful reconciliation; dropping unacknowledged work preserves it for retry.
- Remove full-blob `ChangeEvent` accumulation from Redb, IndexedDB, and KV commit paths:
  - Redb publishes `Mutations::invalidations()` directly (including table drops and excluding net no-ops) instead of copying full value blobs or dropping the invalidation vector.
  - IndexedDB publishes one notification per committed transaction instead of calling both invalidation and blob-event signals.
  - KV `commit()` publishes compact key/generation invalidations without re-reading every modified document's full history into memory.
  - `InMemoryKernel` uses the same invalidation-only signal contract.
- Update the native Storage runtime's policy watcher and per-Resource sync workers to wait on coalesced wakeups and capture/acknowledge per-peer invalidation tokens instead of calling `events().next()` and exiting on `None` or yielding in a spin loop.
- Update `ofdb` design documentation so the documented subscription contract matches the implementation.

### 2. Wire selected sync into production SQL and KV paths
- Maintain one independent, unmerged change subscription per `(peer, Resource)` relationship in the native Storage replication runtime and any persistent sync runner.
- Pass captured SQL invalidations through `HistorySession` into `synchronize_selected_with_stage_factory_checked` instead of hardcoding broad `synchronize_with_stage_factory_checked`.
- Pass captured KV invalidations through the KV `Database` facade into `synchronize_selected_validated` instead of hardcoding `All`.
- Fall back to `All` only on first sync with a peer, reconnect/restart, policy/selection reset, catalog/dependency invalidation, or ring gap. Acknowledge the captured watermark only after the exchange succeeds.
- Keep local commit wakeups separate from remote delivery: empty local selection still participates in negotiation when triggered by a remote wakeup or explicit reconciliation.

### 3. Eliminate redundant SQL full-history exports and writer-lock stalls
- In `HistorySession::serve_pull`, deliver directly from the single captured read-only snapshot (exported units and computed revision) without importing those units into a temporary in-memory engine and running a second discovery/export pass.
- In `HistorySession::reconcile_replica`, reuse already-computed history revisions and exported snapshots instead of calling `history_revision()` repeatedly on unchanged handles (`database`, `snapshot`, `candidate`).
- In guarded publication (`publish_initial_history_with`), validate the staged candidate once and avoid calling `export_transaction_history` twice under the live destination writer lock when comparing/publishing. Track or verify revisions via a single read pass or a maintained history-revision summary committed atomically with mutations (or single pre-merge read plus deterministic delta verification when candidate extends expected).
- Remove any temporary duplicate staging when a pre-validated export already satisfies snapshot immutability.

### 4. SQL protocol multi-frame inventories, batched export, and metadata handling
- Allow SQL `Inventory` messages to span multiple bounded frames instead of silently dropping rows after 1 MiB and forcing snapshot fallback.
- Add a batched `export_changes` operation to `RowReconciler` so `build_outbound` opens one read transaction for a batch and reconstructs each modified row document at most once regardless of how many missing changes it exports.
- Include metadata digest comparison separately from document state so rows with unchanged nonempty metadata still transfer incremental changes instead of always falling back to full snapshots.
- Avoid repeated `serialized_size` probes and slice cloning when chunking outbound frames.
- Bump the SQL sync protocol version cleanly with no legacy wire adapter.

### 5. Scoped SQL catalog validation and lightweight cache keys
- In SQL history apply, avoid re-scanning all four catalog tables when a batch does not touch catalog rows and the manifest's catalog entries are already validated in the session.
- Scope catalog validation checks to affected tables/indices and their direct dependencies whenever possible.
- Key `CatalogSnapshots` by content digest or transaction revision rather than storing and byte-comparing full raw catalog table vectors.

### 6. Single-pass KV change/snapshot import
- Refactor `KvTransaction::import_changes` and `KvTransaction::import_snapshot` to share an internal helper that accepts an already-loaded document and head state.
- Eliminate repeated `history()`, `latest()`, and `read_document()` calls inside one import (currently up to 9× per key).
- Determine whether a key changed by comparing head hashes directly instead of extracting full `KvHistory` before and after.
- Skip redundant `document.save() != payload` round-trip encoding for internally constructed documents coming from `import_changes`. Keep canonical validation on untrusted wire snapshots.

### 7. KV wire protocol manifest pre-check, single inventory pass, and scoped validation
- Bump the KV history protocol version cleanly (no legacy adapter) to:
  - Exchange a compact `(logical key, generation, head digest)` manifest first so identical documents skip transferring change-hash inventories.
  - Exchange missing-key inventories once per bidirectional session instead of four times across two symmetric directions.
  - Support compact hash-only history queries in `KvStore` so inventory construction does not run `read_document` or allocate dependency vectors.
- In `send_direction`, reuse previously loaded histories/heads within the batch transaction, avoid rebuilding a `BTreeSet` per item, compute inventory frame packing analytically (no decrement-by-one `encoded_size` loop), and pipeline or combine snapshot/delta batches where safe.
- In `apply_batch`, replace `tx.scan_all(i64::MIN)` when `validate.is_some()` with targeted reads for only the keys touched by the incoming batch. Avoid re-reading `tx.history()` for recovery items when the applied snapshot already proved head containment.

### 8. Browser File System sync only transfers changed Content Revisions
- In `watchStorageFileSystem`, identify dirty or missing File Entries from the completed metadata exchange (and local pending uploads / missing local content checks) instead of recursively scanning the entire tree and opening a WebSocket for every file on every round.
- Keep fallback full verification explicit (for initial restore or gap recovery), and never open upload/download sockets for File Entries whose remote and local Content Revisions already match.

### 9. Storage transport auth, limits, backoff, and runtime scheduling
- Align Storage WebSocket SQL upgrade limits (`max_message_size`, `max_frame_size`, `max_session_bytes`) with SQL protocol limits (1 MiB frame, 64 MiB default session) so transports reject oversized frames before unnecessary buffering.
- Avoid redundant double authorization checks inside `receive()` (before and after reading a frame) where a single check after frame receipt plus the pre-apply/pre-send guard provides the same revocation boundary without doubling IdP/catalog lookups per frame. Keep strict pre-apply checks under the writer lock and immediate fencing on policy invalidation.
- Add bounded exponential backoff with jitter to `watchSqlSync` on errors, and reuse an authorized session/token within one reconcile sequence where compatible with Storage's intent checks.
- In `StorageReplicationRuntime`, raise/add jittered backoff beyond a flat 100 ms initial retry loop, coalesce rapid catalog wakeups, and scope `configure()` updates to changed Resources/peers where feasible rather than re-authorizing the entire peer × Resource matrix on every wakeup.

### 10. Remove duplicate commit watchers in Password Manager
- Keep a single `database.onCommit` subscription per open vault database between `Session` and `EncryptedVault`, routing cache invalidation and UI listeners through one handler so each commit invalidates and refreshes once.

## Testing Decisions

Good tests verify external behavior and measurable work budgets, not internal helper layouts. Use the highest existing seams:

1. **Change signal and backend invalidation seam (`ofdb-btree`, `ofdb-btree-redb`, `ofdb-kv-store`, `ofdb-sql-engine`):**
   - Test ring wraparound (>128 commits) returns `All` gap fallback without skipping or stalling.
   - Test pending wakeups never drop across repeated polls, and unacknowledged tokens remain pending after error/drop.
   - Test table drops, net no-ops, and Redb/IndexedDB/in-memory commits emit single invalidations with no full-blob retention.
   - Prior art: existing tests in `db/btree` (`changes_tests.rs`), `db/btree-redb` (`changes.rs`, `commit_invalidation.rs`).

2. **SQL sync and codec seam (`ofdb-sql-history`, `ofdb-sql-engine-automerge`, `ofdb-sql`):**
   - Operation-count regression tests asserting:
     - Established single-row edit with selected sync performs bounded discovery (zero full-table scans, zero snapshot exports, minimal summary reads).
     - Multi-frame SQL inventories exceeding 1 MiB transfer all row inventories without silent truncation or snapshot fallback.
     - Exporting multiple missing changes for one row reconstructs the row document once.
     - Unchanged metadata does not force snapshot fallback.
     - `serve_pull`, `reconcile_replica`, and guarded publish do not repeat full-history exports unnecessarily.
     - Catalog validation skips redundant full scans on data-only batches after catalog validation.
   - Prior art: `db/sql-history` tests, `db/sql-engine-automerge` tests (`catalog_cache_history.rs`, `catalog_snapshot.rs`, `transaction_catalog.rs`).

3. **KV store and sync seam (`ofdb-kv-store`, `ofdb-kv`):**
   - Operation-count and behavior tests asserting:
     - Unchanged keys skip change-hash inventory exchange after manifest match.
     - Bidirectional sync exchanges missing inventories once instead of four times.
     - `import_changes` handles missing dependencies, snapshots, tombstones, and new generations with one document load/merge pass and no redundant `save()` round-trip.
     - Candidate validation reads only touched keys, not `scan_all`.
   - Prior art: `db/kv/src/history/session_tests.rs`, `db/kv-store/tests/history_memory.rs`, `db/kv-store/tests/backends.rs`.

4. **Storage runtime and WebSocket sync seam (`storage-server`):**
   - Test that native `StorageReplicationRuntime` uses per-peer selected invalidations on steady-state edits, survives idle/empty wakeups without exiting or spinning, and recovers to `All` after gaps or reconnects.
   - Test WebSocket SQL framing rejects oversized frames above the aligned limit and enforces revocation before apply/send without double-checking every received frame.
   - Test that `StorageReplicationRuntime` does not re-authorize every Resource on unrelated single-Resource wakeups (or coalesces bursts).
   - Prior art: `services/storage-server/tests/storage_replication_selection.rs`, `sync_tests.rs`, `sync_authorization_tests.rs`.

5. **SDK and app seam (`@ofsdk/sdk`, Password Manager):**
   - Test `watchStorageFileSystem` opens upload/download sockets only for changed/missing files across repeated rounds.
   - Test `watchSqlSync` backs off on repeated errors and stops cleanly on abort.
   - Test Password Manager fires one cache invalidation and one listener refresh per committed vault write.
   - Prior art: `packages/sdk/src/index.test.ts`, `packages/sdk/src/fs-sync.test.ts`, `apps/password-manager/src/lib/vault/vault.test.ts`.

## Out of Scope

- Changing authorization ownership, Resource Grant semantics, Selection rules, or Member Role limits.
- Durable replay logs, transparent multihop mesh sync, or cross-tab IndexedDB broadcast coordination.
- Backward-compatibility adapters, migrations, or dual implementations for old SQL/KV wire versions or obsolete event APIs.
- Chunking a single SQL row or KV document whose encoded payload exceeds one frame limit.
- Production qualification claims for unsupported browsers, WAN topologies, or Linux FUSE shared-Replica mounts.
- New benchmarks or load-testing infrastructure beyond deterministic operation-count and acceptance tests.

## Further Notes

- Dependencies: `ofdb-btree`, `ofdb-sync`, `ofdb-sql-engine-automerge`, `ofdb-sql-history`, `ofdb-sql`, `ofdb-kv-store`, `ofdb-kv`, `storage-server`, `@ofsdk/sdk`, and `apps/password-manager`.
- Advances [M2 and M3 of the product goal](../../docs/goal.md#milestones) (and supports M4 File System and KV readiness) by making realtime and offline snapshot sync minimal and predictable.
- Current evidence: findings come from static review of the current repository state. No tests or benchmarks were executed during spec authoring.
- Qualification note: unit and operation-count tests prove reduced work and correctness for the tested fixtures; real-backend browser and native Storage runtime tests are required to claim end-to-end improvement.
