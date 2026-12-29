# Reliable, bounded, delta-first SQL synchronization

Status: ready-for-agent

## Problem Statement

SQL synchronization currently fails correctness, scalability, and latency requirements across native Storage Replicas, signed-in browser sessions, and direct browser connections:

- Valid concurrent CRDT merges can fail `ComparePublish` because discovery manifests hash Automerge heads while `SyncStateUnit` and `history_revision` hash raw deflate-compressed `AutoCommit::save()` bytes that vary with merge and compaction order.
- `btree-automerge` derives `ActorId` from each Logical Row UUID, so `store_row` and `merge_row` schema stamping can emit identical `(ActorId, seq)` operations on distinct Replicas, and `merge_row` drops post-load schema stamps when writing raw incoming delta bytes.
- `run_compaction` can delete its own newly written snapshot when heads do not change and deletes `DocumentType::Metadata` records. Neither local SQL `UPDATE`s nor incoming sync deltas run compaction, and every `UPDATE` rewrites full `\0engine_columns` layout metadata into Automerge, bloating deltas and creating spurious CRDT conflicts on concurrent multi-column edits.
- Established browser sync (`ReplicaIntent::Sync`) bypasses `HistoryRecord` primary-key, stable-column, and encrypted-envelope provenance checks plus application candidate validation, permitting split encrypted envelopes in live storage that later brick reload staging.
- `stage_history` requires identical table schemas and identical `_ofdb_migrations` version sets on both peers, blocking rolling application schema upgrades from propagating across Browser, Storage, and Direct Peer Replicas.
- Scoped sync (`TableScope` / `inspect_history`) validates multi-change row deltas against uncommitted base storage instead of cumulative staged state, rejecting valid multi-change deltas and misvalidating queued single-change dependencies.
- One oversized Logical Row ($> 1\text{ MiB}$ compressed history) permanently bricks synchronization even after `DELETE`, because tombstones retain and export full Automerge documents and row snapshots cannot span frames. Monotonic `ReceiveBudget` accounting (`~3x` payload without releasing disk-staged batches) permanently blocks initial sync and cold restore above `~21 MiB` of retained history.
- Async `SyncMessage::Abort` frames are polled once with `.now_or_never()` and silently dropped on WASM and yielding async transports. Outbound export tears snapshot isolation by opening separate transactions across `discover`, per-row `build_outbound`, and `recovery_snapshots`.
- `SyncSelection::Selected` never executes in production: native Responders pass `&mut None` for subscriptions, native Initiators call `Uuid::from_slice` on 51-byte encoded `DocumentChangeKey` physical keys, zero-change pending work maps to `All`, and WebSocket, WASM, and `directReplica` sessions omit selection.
- Every data sync batch runs `rebuild_table`, wiping all table indexes, reconstructing every Automerge row in the table three times, and running an $O(N^2)$ `Vec` unique-key check. `ComparePublish`, `publish_local`, and `directReplica` clone and reconstruct whole Databases (`~25x` per 1-row browser edit; 2x full-DB transfers over WebRTC).
- Remote-applied sync commits and local receipt/journal metadata writes (`ofdb:local:publish-receipts`, `ofdb:local:initial-restore`) pollute physical commit signals, triggering immediate bounce-back sync sessions, false UI `onCommit` refreshes, watermark advances on cancellations, and `SqlInvalidation::All` escalations.
- Dedicated Redb `Engine::read_transaction` acquires the exclusive writer mutex, opens a `redb::WriteTransaction`, and touches all four catalog tables while scanning `list_tables()` on every key operation. IndexedDB sync staging executes a separate `readonly` transaction per written key plus per-frame `PublicationFence` transactions that abort and livelock uploads during concurrent user edits.

This work advances M2 and M3 in [the product goal](../../docs/goal.md).

## Solution

Replace the current SQL sync wire protocol, physical row-summary layout, dual browser sync paths, and brute-force index/publication pipelines in one clean cutover with no backwards compatibility, no migrations, and no legacy version shims. Identify every Logical Row state by canonical CRDT heads and metadata digests. Stream bounded, multi-frame discovery and delta transfers from pinned read-only snapshots. Maintain derived indexes and staged `HistoryRecord` validation incrementally on changed Logical Rows only. Isolate logical SQL commit signals from remote-apply echoes, derived indexes, and local sync metadata so established peers exchange only changed rows.

## User Stories

1. As a User, I want concurrent offline edits to different columns or rows on two Devices to converge deterministically without spurious conflicts or `ComparePublish` rejections.
2. As a User, I want encrypted field envelopes (`ciphertext`, `nonce`, and companion fields) validated on every sync round—initial and steady-state—so concurrent edits never produce undecryptable split rows.
3. As a User, I want an application upgrade with new additive or sequential SQL migrations on one Device to synchronize cleanly and upgrade peer Replicas without deadlocking.
4. As a User, I want active local editing in the browser to remain fast and never abort or livelock background synchronization.
5. As a User, I want large SQL Databases and long-edited rows to synchronize and cold-restore across bounded frames and resumable sessions, and I want deleting data to reclaim sync payload weight rather than bricking the Replica.
6. As an application developer, I want local SQL writes rejected upfront with an explicit limit error if a row would exceed the declared sync contract, and I want remote abort reasons delivered reliably across WebSocket, Iroh, and WebRTC transports.
7. As a Storage operator, I want idle sync rounds to read zero row documents, single-row edits to read, validate, index, and transfer only that row's delta, and read-only sync exports to run concurrently with local writers.
8. As a Resource owner, I want authorization, Resource Grants, and exact Device Selection checked through final batch publication without retaining unbounded metadata garbage.

## Implementation Decisions

### 1. Clean cutover: delete broken formats, dual paths, and legacy shims

- Replace the SQL sync protocol, Storage SQL WebSocket sync protocol, native database stream protocol, direct browser replica protocol, and physical SQL row storage format directly. Keep no protocol version negotiation, legacy wire decoders, data migrations, or compatibility adapters. Reject old stores and incompatible peers explicitly.
- Delete `ChangeSubscription::events()` (`EventStream`) from `btree` and `ofdb-sync`; keep only revision-backed `changed()`, `pending()`, and `acknowledge()`.
- Delete deterministic `DocumentChangeKey::actor_id()` from `btree-automerge`. Delete raw-byte digest computation from `SyncStateUnit`. Delete the unvalidated `established` bypass in `reconcile_replica` so one unified delta-validation pipeline governs initial attach, reload, steady-state sync, and direct peer sync.

### 2. Canonical CRDT row identity, Replica actors, compaction, and tombstones

- Require an explicit Replica-unique `ActorId` (generated per open Replica handle or operation, never from `DocumentId`) on every Automerge mutation path (`encode_row`, `store_row`, `merge_row`, and conflict resolutions). Ensure `merge_row` records any catalog schema-identity stamp and column mutation in one saved incremental chunk whose `DocumentChangeKey` hash matches its exact stored bytes.
- Define every Logical Row digest and `HistoryRevision` strictly from canonical logical state: `SHA-256(sorted_automerge_heads, canonical_row_metadata)`. Never hash `AutoCommit::save()` bytes for manifest comparison, candidate verification, or `HistoryRevision`.
- Write `\0engine_columns` layout metadata only on row creation or when the active column layout changes, never on ordinary column `UPDATE`s. Concurrent updates to distinct columns on two Replicas must merge with zero conflicts.
- Persist a compact per-row summary record (current Automerge `heads`, `RowMetadata`, physical delta count, and physical byte size) updated atomically with each row write. Use this summary during discovery, scans, and `HistoryRevision` checks so unchanged and tombstoned rows never reconstruct Automerge documents just to read heads or deletion status.
- Mutate each row from one loaded `AutoCommit` document per transaction (eliminating double reconstruction across `encode_row` and `merge_row` and applying all $C$ incoming changes for a row to one reconstructed document instead of $C$ reconstructions).
- Compact physical `Incremental` records into one `Snapshot` when `delta_count` or `delta_bytes` crosses threshold **and** `delta_count > 1`. Preserve `RowMetadata`, never delete the newly written `Snapshot` key when heads match an existing key, and emit zero logical commit invalidations for compaction-only rewrites.
- On `DELETE`, record the causal Tombstone in `RowMetadata` (retaining immutable primary-key and `HistoryRecord.stable` identity claims required for provenance checks) and prune superseded Automerge column-value history chunks so deleted rows carry bounded $O(1)$ tombstone state rather than unbounded historical payloads.

### 3. Bounded multi-frame streaming, compact heads discovery, and pinned snapshots

- Replace single-frame row/inventory limits and full-session `Outbound` memory buffering with streaming, multi-frame continuations across selection, discovery, change transfer, snapshot transfer, and recovery. Size every frame from one shared encoder limit that accounts for outer Storage/peer framing overhead. Allow large supported row snapshots and multi-change deltas to stream across multiple ordered chunks; stage and validate complete units before atomic batch commit.
- Enforce explicit maximum row value and per-row retained-history limits at local SQL write admission (`INSERT` and `UPDATE`), returning `ErrorKind::LimitExceeded` before commit so an admitted local transaction can never poison future synchronization.
- Separate active in-memory working-set limits from total disk-staged (`O_TMPFILE`) or paged session transfer volume. Refund or bound in-memory stage buffers as batches flush or commit. Compare and restore large Databases across bounded key ranges with resumable range cursors scoped to `(Resource, peer, scope)` so Replicas well above 64 MiB converge across one or more sessions without repeating completed prefixes.
- Group wire entries by interned table ID per range/frame instead of repeating table name strings on every key. Compare table-level digests (and bounded range digests on large tables) first, then compare per-row `(heads, metadata)` summaries. For matching tables, ranges, or row heads, send zero change hashes and read zero Automerge documents. For differing rows, exchange Automerge `heads` (using `get_changes(&shared_heads)` for common-ancestor fast paths and bounded Bloom/head negotiation for divergent branches) so wire inventory size does not scale with total lifetime row commits.
- Pin one read-only storage snapshot per bounded discovery-and-export page so advertised summaries and exported deltas/snapshots come from the exact same transaction view. Release storage snapshots before awaiting remote network round-trips when paging, revalidating range boundaries on resume.
- Replace all `.now_or_never()` abort sends with bounded `async` `.await` delivery before closing the transport. Lazily create staging handles only when the first record of a stage arrives (zero `O_TMPFILE` syscalls on no-op rounds) and batch `SharedSyncStage` writes instead of committing one Redb write transaction per staged record. Pipeline bidirectional send/receive phases where the transport supports full-duplex streams.

### 4. Unified delta staging, rolling migrations, and non-blocking publication

- Unify browser, direct-peer, and scoped reconciliation on delta-first staged validation:
  1. Compare pinned remote and local summaries/checkpoints to transfer only missing catalog and row deltas (or chunked row snapshots on bootstrap/gaps) into a lightweight delta overlay over the pinned base read snapshot—never cloning or transferring unchanged rows.
  2. Validate multi-change row deltas cumulatively in dependency order against base + prior staged changes in the batch, fixing `inspect_history` for multi-change and chained deltas.
  3. Enforce `HistoryRecord` primary-key uniqueness, `stable` column immutability, atomic `envelope` group provenance, deterministic `resolve_by` split-envelope resolution, and caller candidate validation incrementally on touched tables and candidate Logical Rows only.
- Support forward-compatible rolling migrations in staged reconciliation: accept peer histories where one Replica's `_ofdb_migrations` ledger (version, description, fingerprint) is an exact prefix subset of the other's and its catalog DDL extends cleanly to the superset schema. Fast-forward the older Replica's catalog and deduplicate untouched migration ledger inserts deterministically; reject only divergent or conflicting migration histories for the same version.
- Replace whole-database `ComparePublish` and `publish_local` scans with guarded delta publication:
  1. Verify expected base `HistoryRevision` (or table/row frontier digests) using persisted per-row summaries without reconstructing unchanged Automerge documents, merge and index only mutated rows in the candidate delta, and verify the resulting `HistoryRevision` incrementally.
  2. Remove per-frame IndexedDB `PublicationFence` checks. Export outbound browser publication deltas from one pinned local snapshot; if concurrent local user writes commit while remote `ComparePublish` is in flight, let the valid remote publication complete (advancing Storage to include the uploaded snapshot) and merge/rebase the new local delta on the local Replica without aborting the socket or leaving dirty cancellation journals.
  3. Retain publication and cancellation receipts in `ofdb:local:publish-receipts` with bounded capacity/TTL pruning (evicting oldest terminal receipts beyond a fixed window) so local receipt storage never grows without bound.

### 5. True read-only transactions, incremental indexes, and clean commit signals

- Split `Kernel` transactions into `ReadTransaction` and `WriteTransaction`:
  - On dedicated Redb Replicas, implement `ReadTransaction` with `redb::Database::begin_read()` (no `admission` writer mutex, no `WriteTransaction`, no `ensure()` catalog table creation) so sync discovery, snapshot serving (`serve_pull`), receipt lookups, and `SELECT` queries run concurrently with writers and each other.
  - On IndexedDB, execute read-only transactions at a pinned revision without running `ensure_table` (`4x hasTable`), and batch write-transaction staging without issuing per-key pre-read `readonly` transactions.
- Fix storage and index hot paths:
  - In `btree-redb`, open existing tables directly and match `TableError::TableDoesNotExist` instead of scanning `list_tables()` on every read/write; stream `range` iterators lazily instead of allocating full-table `Vec`s; remove the duplicate `mutations.invalidations()` call in `commit_checked`; and use `BTreeMap::range` on both `SharedWriteTransaction` and `btree-indexeddb::Transaction` write overlays (eliminating $O(W^2)$ overlay scans).
  - Read `RowMetadata` inline from the single ordered B-tree range stream during `scan_rows`, `scan_row_states`, and `observe_table_state`—skipping Automerge reconstruction entirely for tombstoned rows in `scan_rows` and eliminating $N$ separate metadata point-gets.
  - Return `(old_row, new_row)` from `merge_state`, `apply_change`, and `delete_row`, and update derived indexes incrementally via prefix-seeked B-tree operations (replacing $O(N^2)$ `Vec` unique scans and full-index linear scans in `unique_key_exists` and `deleted_unique_claim_exists`). Run single-pass `rebuild_table` only when catalog table/index definitions change, and remove redundant `rebuild_table` calls from `mutate_transaction` and `mutate_rows`.
- Clean commit signals and end-to-end selective sync:
  - Tag committed transactions with commit origin (`LocalClient`, `RemoteSync`, `LocalMetadata`) and filter out derived-index storage tables and reserved local tables (`ofdb:local:publish-receipts`, `ofdb:local:initial-restore`) before recording logical SQL invalidations, advancing `change_watermark()`, or firing `Database.onCommit`.
  - Do not wake outbound sync loops (`StorageReplicationRuntime` or browser `watchSqlSync`) on `RemoteSync` or `LocalMetadata` commits; fire UI `onCommit` listeners on actual SQL data/schema changes (`LocalClient` and `RemoteSync` with non-empty logical changes), never on journal/receipt writes. Update `watchSqlSync` with the post-publication remote watermark returned by Storage so a local upload never schedules a redundant follow-up poll sync.
  - Expose `Database::committed_invalidations` on `ofdb-sql`. Retain per-peer `ChangeSubscription` / frontier checkpoints across sessions for **both** Initiator and Responder roles in native Storage replication, signed-in WebSocket sync (persisting the established Resource/frontier binding in local metadata across reloads), and `directReplica` sessions, mapping zero-change pending work to an empty selection so idle rounds transfer minimal control bytes and touch zero tables.

## Testing Decisions

Validate through the public `ofdb-sql` Rust facade, `@ofsdk/sql` WASM/IndexedDB browser tests, `@ofsdk/sdk` sync orchestration tests, and real `storage-server` native Iroh and WebSocket process scenarios. Run boundary tests with small configured frame/page limits and capacity suites with production limits.

| Scenario | Acceptance |
| --- | --- |
| Canonical digests and CRDT actors | Concurrent multi-column and same-column edits across two Replicas (via `execute_sql`, `put_row`, and sync) use distinct `ActorId`s, produce zero `\0engine_columns` conflicts on disjoint column edits, and produce identical `HistoryRevision`s regardless of merge or compaction order. `ComparePublish` succeeds on concurrent merges. |
| Compaction and tombstone reclamation | 1,000 updates to one row trigger safe snapshot compaction, preserve `RowMetadata`, keep physical records bounded, emit zero logical invalidations on compaction-only writes, and survive `1 MiB` single-snapshot edge cases without self-deletion. Deleting a large row prunes value history, retains Tombstone and PK/stable provenance, and keeps the Replica syncable. |
| Write-time limits and >64 MiB paging | Over-limit row writes fail at `INSERT`/`UPDATE` with `ErrorKind::LimitExceeded` before commit. Supported multi-frame rows ($> 1\text{ MiB}$) and Databases $> 64\text{ MiB}$ (and $> 500,000$ cumulative edits) cold-restore and converge across bounded chunks and resumable range continuations within bounded RSS. |
| Unified envelope provenance and rolling migrations | Both initial attach and steady-state established sync enforce `HistoryRecord` envelope provenance, `resolve_by` split-conflict resolution, and candidate validation without cloning unchanged rows. Multi-change row deltas pass scoped `inspect_history`. A Replica on Migration $V+1$ upgrades a peer on Migration $V$ cleanly and rejects only conflicting same-version migrations. |
| Concurrent local edits and abort delivery | Continuous local browser writes during an in-flight `ComparePublish` neither abort the upload nor livelock sync; both remote publication and subsequent local edits converge. Intentional validation/limit aborts deliver `SyncMessage::Abort` reasons reliably over async WASM, WebSocket, and Iroh transports. |
| Read concurrency and incremental index/sync cost | On dedicated Redb, a local write commits while a sync export read is open, and `list_tables()` is not called on key ops. With 10,000 unrelated indexed rows, an idle round reads 0 Automerge documents (both roles, native, WebSocket, and `directReplica`), a 1-row edit reconstructs and re-indexes only that 1 row (0 full-table `rebuild_table` passes, 0 IndexedDB per-key pre-reads), and receiving a remote edit or writing receipts triggers 0 bounce-back sync rounds and 0 `SqlInvalidation::All` escalations. |

## Out of Scope

Backwards compatibility with SQL sync v9 or older Redb/IndexedDB physical layouts, automatic migration of existing development `.data` directories, cross-Database distributed transactions, KV or File System protocol changes, and global Tombstone garbage collection that requires causal stability proofs across permanently offline Replicas.

## Further Notes

`ofdb-sql` owns SQL persistence, CRDT row history, compaction, index maintenance, and delta staging. `Storage` owns Resource catalogs, Resource Grants, exact Device Selection, and transport admission. `@ofsdk/sdk` owns browser scheduling, token acquisition, and peer session lifecycles. Transport adapters must consume only the public `ofdb-sql` `Database` and `Client` facades.

Update `db/design.md`, `services/storage-service/docs/sync-architecture.md`, `services/storage-server/REPLICATION.md`, `openapi/storage.json` (and generated Rust/TypeScript clients if watermark or sync HTTP/WS payloads change), and `README.md` alongside implementation so stable documentation reflects current behavior.

Recommended implementation order:
1. Storage kernel read/write transaction split (`btree-redb`, `btree-indexeddb`), B-tree hot-path fixes, and Replica-unique `ActorId` + safe compaction/tombstone format (`btree-automerge`, `sql-engine-automerge`).
2. Incremental index maintenance (`sql-engine`), canonical heads-based digests/summaries, and clean origin-tagged commit invalidations (`btree`, `sql-engine-automerge`, `ofdb-sql`).
3. Streaming multi-frame heads/Merkle sync protocol, pinned-snapshot range continuations, async abort delivery, and write-time row limits (`sql-history`, `ofdb-sql`).
4. Unified delta-staged `HistoryRecord` validation, rolling migration fast-forward, delta `ComparePublish`/`publish_local`, receipt pruning, and non-blocking browser publication (`sql-history`, `ofdb-sql`, `sql-wasm`, `@ofsdk/sql`).
5. Production per-peer selective checkpoints, post-upload watermark return, and bounce-back suppression across `storage-server`, `@ofsdk/storage-sync-client`, and `@ofsdk/sdk`.
