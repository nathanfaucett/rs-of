# Design

## Overview

The `ofdb` workspace contains separate SQL and KV stores. SQL engine writes commit schema/catalog, row state, tombstones and derived indexes atomically. Replication is transport-neutral and implemented by each store's sync crate; peer discovery, resource authorization and network framing are caller responsibilities.

## SQL engine

Catalog DDL and sync use the ordinary row codec, transaction, and tombstone paths described below; the parallel schema-change and catalog-entry protocols have been removed.

SQL transactions reuse the table and field catalog for reads and writes. The first data write also loads index definitions and index fields. Each DDL statement clears the snapshot before changing the catalog. Sync applies incoming catalog changes through its own storage transaction.

The engine owns canonical database state and exposes transactions to local callers and sync. The four internal catalog tables (`tables`, `table_fields`, `indices`, `index_fields`) are the sole source of SQL schema and can be queried directly through SQL. `db/sql-engine/src/schema.rs` owns their storage names, plain value-row structs, and fixed built-in row layouts, and converts queried rows into `TableSchema` and `IndexSchema`. Table and index definitions are ordinary catalog rows with independent UUIDv7 primary keys; competing definitions for one name, and for one column of a table, select the greatest row UUID. Tables are identified by name, and derived index storage uses the index name directly, not a UUID or internal prefix. The four catalog names are reserved for both tables and indices; other table and index names share one storage namespace, including historical cross-kind name claims. Former `__engine_` names have no special reservation or compatibility behavior. The engine maintains derived indexes atomically when local or incoming state is applied. Dropping a table deletes its contents and dependent schema definitions; deleting a losing definition does not drop the named table. An index name can be reused with a new definition, and cleanup of an inactive definition preserves storage owned by an active same-name index. Existing databases using the old catalog and index storage names require fresh storage or manual migration; there is no automatic compatibility layer.

The Automerge SQL engine generates every Logical Row identity as RFC UUIDv7. For a single `UUID` primary key, omit the key or use `DEFAULT` and read the generated key with `RETURNING`. `INSERT … DEFAULT VALUES` inserts one row with a generated key and the other column defaults. Both embedded and remote Clients reject explicit keys, including explicit UUIDv7; `NULL` is not a default. UUIDs remain valid as ordinary data and as components of composite keys. Natural and composite keys use a separate generated Logical Row identity. Replication preserves peer UUIDv7 identities without a wire change. The independent PostgreSQL backend is unchanged.

Concurrent row values may be retained as conflicts by the Automerge row codec. Deterministic canonical ordering determines the visible value; an explicit resolution settles a conflict. Deleting a table or index marks its current catalog row with the ordinary row-codec tombstone, never a `deleted` value column, through the same codec and sync path as a user row. A tombstoned greatest UUIDv7 keeps the logical name absent; tombstones participate in winner selection but do not appear in search results. An older live row or stale snapshot cannot restore it. Recreating a name creates a new, greater UUIDv7 row instead of clearing the tombstone. This needs no separate schema-version table, schema tombstone protocol, or compatibility path. Old database files must be discarded and recreated after the format changes.

## Native SQL open and bounded reads

`Database::open` may initialize missing or empty native persistence. Owners reopening acknowledged resources must use `Database::open_existing`, which validates an existing file without creating or initializing it. Both retain the permanent retirement fence.

`Client::transaction()` exposes `Transaction::set_read_limits(entries, bytes)` for native Redb transactions. Configure it once, before execution. The cumulative native budget counts key/value bytes and entries across catalog reads, repeated scans, and old-value mutation reads. Borrowed native encodings are checked before owned key/value decoding or range accumulation. A separate cumulative decoded scalar-row budget uses the same limits for SELECT scans, mutation matching, and inserted/updated rows. It accounts for row/value storage plus text/blob payloads (including empty and defaulted fields), and is checked before scan/result accumulation or mutation encoding, including rows later excluded by WHERE, LIMIT, or OFFSET. JSON/Type decoded rows are unsupported under this budget. Exhaustion returns structured `ErrorKind::LimitExceeded` and aborts the SQL transaction; commit cannot retain prior mutations. Remote and non-native backends fail closed with Unsupported when configuring this native-only facility. Ordinary clients remain unlimited unless explicitly configured.

These are read/materialization budgets, not a hard process-memory, decompression, instruction, wall-clock, or concurrency quota. A codec must decode one row/document before its logical size is known; native encoded reads are bounded before owned allocation. Catalog reconstruction, codec history, and transient encodings have overhead. Callers exposing untrusted SQL must additionally reject data-amplifying shapes (joins, subqueries, computed/repeated projections, and unsupported DDL) before transaction admission. Limits alone do not make unrestricted SQL a safe HTTP workload. The Storage caller owns that restricted SQL contract, authentication, and wire-response limits; no HTTP or application-vault policy belongs here.

## SQL sync boundary

The SQL facade's `Database::synchronize*` methods coordinate a peer session over caller-provided `SyncTransport`. Peers must use the same `SyncMessage` protocol version; a session rejects any other version. Selected endpoints first negotiate the union of `SyncSelection::{All, Selected { tables, rows }}`; either endpoint's All makes discovery broad. Both endpoints must use selected negotiation. The session then exchanges:

- hello and selection chunks;
- a table dictionary, then table and bounded range digests;
- row summaries (canonical heads and metadata) for ranges that differ;
- head ancestors, state chunks, delta chunks, and tombstone batches for rows that differ;
- requests for snapshots when dependencies are missing; and
- page continuation, phase end, completion, or abort.

Frames are bounded to 1 MiB including transport overhead. The wire budget of one session is 64 MiB. A caller keeps a `RangeCursor` and calls `exchange_resumable` so that a larger replica converges over several sessions without a second transfer of completed ranges. A row larger than one frame streams in chunks. Local writes that exceed the row limit fail before commit. A table name has at most 255 bytes, so a peer can bound what it keeps for each row key. Matching tables, ranges, and rows transfer no change data and load no Automerge document. Each discovery-and-export page reads one pinned snapshot. Abort frames are delivered before the transport closes. The transport supplies ordered byte frames, not identity or authorization. Callers must bound incoming reads, authenticate and authorize the resource before sync, and use checked APIs for changing authorization or cancellation.

Discovery uses the persisted per-row summary, so unchanged and tombstoned rows are not reconstructed. `Database::committed_invalidations` turns captured change work into a `SyncSelection`; no pending work gives an empty selection, and unknown or catalog work gives `All`. The caller owns the per-peer change subscription.

A catalog change transfers the affected table and index dependency set as one logical batch. An interrupted batch is discarded and retried, and dependent user-row changes wait for its commit. A catalog batch with an invalid definition is rejected. The engine has no envelope log, causal frontier, checkpoint, quarantine, or transport state.

### Independent history staging

The SQL facade captures each source in one read transaction and reconciles the two histories in private memory. Staging requires matching active table and index schemas and a record policy for each table. It checks the exact primary key and caller-specified stable fields through retained history, including deleted rows. It rejects duplicate keys across Logical Rows and requires each visible encrypted field group to match one live source row. An opt-in policy can resolve a split group using the canonical value of one field. The value must identify one live source, and that source must prove that the required fields were written together. Resolution records one native change over both histories without using timestamps. Otherwise staging rejects unresolved split conflicts. Tombstones remain in the candidate.

`_ofdb_migrations` is an ordinary table. Staging has no rules for it, and only the migration runner reads its meaning. Databases that ran a migration before they merged each keep their row, and the runner reads equal rows for one version as one. Different SQL for one version fails in the runner. An application lists the table in its record policy and runs its migrations in its validator. If the catalog of a peer differs, a browser round copies both histories into memory and gives the caller a private copy of the peer to migrate. The candidate and the publication then carry the upgraded rows. Without this step, different schemas are rejected.

A browser replica round with a matching catalog does not copy either database. The initiator sends row summaries over a pull session and receives only the rows that differ. It reconciles those rows, the rows the peer lacks, and the catalog. The candidate is an in-memory overlay on the local database. A merge that changes a row outside this stage rejects the round. Upload to an empty peer and restore of a pristine replica hold one full history in memory, bounded by `max_session_bytes`. A publication carries the catalog and only the rows that differ. The destination applies them as a delta and requires the resulting `HistoryRevision` to equal the candidate.

A candidate reopened for inspection has no binding. Staging proves field provenance, not authentication, parent-child integrity, or source freshness. It cannot approve publication. Publication would have to verify both snapshots under their respective write fences. The stored format does not change; SQL sync changes only the wire protocol.

## KV store and sync

KV is a separate store of shared `ofdb-value::Value` values under UTF-8 keys. Values include primitives, blobs, and nested JSON objects and arrays. Each key has UUIDv7 generations with Automerge-backed history and tombstones. Updates reconcile values inside the Automerge document, so concurrent nested-map/list edits merge. Concurrent edits to one scalar may retain an Automerge conflict, with deterministic visible-value selection. A tombstone wins a concurrent delete/update race. Setting a deleted key creates a generation greater than its tombstone, including when the local clock is behind it. The greatest UUIDv7 determines visible state. Exchange is explicit through the KV history protocol. The caller owns transport and peer state. The API currently exposes shared value and JSON types, not every native Automerge object type (for example, collaborative text or counters).

The KV store keeps the winning generation, native heads, and history size in a separate summary record. Read-only snapshots support discovery, export, and value scans. The dedicated Redb writer can commit while a read snapshot is open. IndexedDB pages check the same revision. Each open store uses one random Automerge actor for its writes. Storage retains one compact snapshot plus bounded incrementals for the winning generation. Compaction keeps the native lineage and tombstone.

KV history compares latest Generations and compact head summaries in bounded logical key ranges. The peers exchange the union of selected logical keys as pages. Either peer can request broad discovery. For differing histories of one Generation, the peers exchange known heads. An initial transfer, an unknown frontier, or a dependency gap uses a snapshot. Export re-reads the current Generation. Receivers check native hashes and dependencies and validate the reconstructed batch before publication. A gap rolls back the batch before recovery. A recovery snapshot must contain the missing changes or a newer Generation. Fragment receipts confirm memory staging. Applied receipts confirm durable publication. Earlier committed batches survive a later failure.

The transport bounds each read before delivering a frame. KV expiry controls read-time visibility. An authorized transport can retain a range checkpoint for reconnect. Both peers verify the referenced prefix against current summaries before they resume beyond it.

The KV value layout and KV sync messages carry no version. Recreate development KV and File System Replicas that an earlier build wrote.

## Committed selection and peer lifetime

Backend transactions publish invalidations after successful persistence. Redb publishes before releasing writer admission. IndexedDB publishes from the completion observer even if the caller drops the commit future. SQL memory publishes under the successful optimistic-commit state lock. Rollback, failed persistence, conflicts, and net physical no-ops publish nothing. Incoming replication uses the same boundary. KV summary mutations record changes to logical history. KV trees omit recognized raw history records from commit batches, so storage-only compaction stays silent. Derived index bytes are not independent replicated identities.

One signal retains at most **128 commits**, each capped at **128 physical invalidations / 16 KiB of identity bytes**, with oversized commits represented by All. A selected token can combine retained commits; these are retention limits, not total session or transaction-memory limits. Each consumer independently selects work before opening reconciliation reads. Acknowledge only its captured watermark after successful reconciliation; later commits remain pending even if visible during that pass. Error/cancellation drops the token without acknowledgement and retries pending work. `changed()` consumes coalesced wakeups, not selected work. Wrong-consumer or pre-merge tokens are rejected; tokens must also be mapped to their corresponding store/backend.

Keep a separate, unmerged subscription per store/peer relationship. New subscriptions and clones require All; recreate subscriptions on reconnect/restart or peer changes rather than carrying an old peer's frontier forward. Ring gaps/overflow and unknown writes require broad comparison; after success, selective work resumes. SQL maps physical identities to rows/tables/catalog invalidation; KV maps key/generation identities to latest-key selection. Neither retains document payloads or a durable log.

IndexedDB signals cover handles for the same store in one WASM runtime. KV broadcasts broad hints to tabs and workers on successful commits. Readers confirm state through fresh transactions. A durable revision check before selected work detects missed hints, without idle polling. The browser SQL facade exposes coalesced wakeups without history payloads. Redb signals cover handles sharing the same backend owner. Independently constructed wrappers and external writes require broad comparison. SQL memory supports subscriptions under std. KV memory and unsupported kernels require caller-driven broad reconciliation.

**Local notifications cannot observe commits made only on a remote peer.** Callers supply authorized remote wakeups/receive delivery or explicitly invoke both sides of reconciliation, including with empty local selection. Remote pending selection contributes work through negotiation; if it cannot be supplied reliably, request All. Local runners alone do not promise bidirectional realtime delivery. Discard transports after errors and retry with fresh transports. A session is neither globally atomic nor a globally frozen snapshot; complete-row/catalog or KV-batch atomicity and valid earlier committed progress remain intact.

## Measured discovery work

Deterministic fixtures count public reconciler/backend operations, not elapsed time or every private reconstruction in validation/catalog/index work:

| Established one-row SQL edit, both peers combined | Original broad baseline | Selected path |
| ------------------------------------------------- | ----------------------: | ------------: |
| Full snapshot export calls                        |                      49 |             0 |
| Separate history inventory calls                  |                      26 |             0 |
| Nonempty snapshot digest reloads                  |                      48 |             0 |
| Direct history summary reads                      |                not used |             2 |
| Table/row-ID discovery scans                      |                   broad |             0 |
| Native change frames from source                  |                       1 |             1 |

`sql-engine-automerge/tests/change_detection.rs` asserts the selected budgets and combined metadata/deletion convergence. The KV fixture in `kv-sync/tests/selective.rs` establishes 101 keys per peer, edits one selected key, and asserts four total directional inventory entries, no snapshots and fewer than 100 physical record reads per peer. Replay sends no data. These fixtures demonstrate selected discovery reduction, not constant work for arbitrarily large document histories. Broad fallbacks and selected-history enumeration retain the costs described above.

## Bound SQL and KV cost and capacity

Bound SQL and KV sessions run with different limits and staging behavior:

- **SQL limits:** `MAX_MESSAGE_BYTES` and `MAX_APPLY_BATCH_BYTES` are 1 MiB (`1,048,576` bytes), `DEFAULT_MAX_SESSION_BYTES` is 64 MiB of wire frames, and `DEFAULT_MAX_WORKING_SET_BYTES` is 16 MiB of in-memory working set, which is refunded as batches apply. Dedicated Linux Redb Replicas stage incoming records in unnamed `O_TMPFILE` files beside the Replica; `serve_pull` checks `O_TMPFILE` location requirements via `native_stage_factory` and sends a captured snapshot without creating a stage file. These budgets exclude existing local Replica state, engine decompression, and process memory.
- **KV limits:** Owner frames are at most 1 MiB. Native Storage reserves space for stream and metadata framing. The default range has up to 256 summary entries within 1 MiB of discovery data. A data batch has at most 128 keys. Each pending message is subject to a 64 MiB wire and working-data budget. KV bounds the key range and buffers one reconstructed batch at a time. A reconnect compares authoritative state and skips already retained history.
- **KV admission:** A key can contain up to 16 KiB of UTF-8. One native change can contain up to 2 MiB of uncompressed data. Local edits can retain up to 8 MiB of native history, 131,072 operations, and 16,384 changes in one Generation, with room reserved for its Tombstone. A Blob or Text write is one operation, so the change and byte limits bound repeated edits: a key has fewer than 16,384 edits per Generation, and fewer if its values are large. A File System entry has the same limit for its metadata changes. Merges and deletes can retain twice these limits, which is sufficient for two full histories; three or more full concurrent histories can exceed it. Delete and set the key again to start an empty history. Wire snapshots contain uncompressed, length-bounded native changes. Reads, writes to other keys, and new Generations remain available after a capacity rejection.
- **Over-limit SQL errors:** A session over its wire or working-set budget fails with `SyncError::SessionTooLarge`; a frame over the limit fails with `SyncError::MessageTooLarge`. Complete apply batches stay committed, and `exchange_resumable` continues from its `RangeCursor`. `receive_publication` stages in private memory, so any failure returns the error and leaves destination data and uncommitted receipts intact.
- **Storage HTTP SQL cap:** `POST /storage/databases/{id}/sql` returns `400 {"code":"invalidRequest"}` for statements over 16 KiB or more than 128 parameters, and returns `413 {"code":"limitExceeded"}` for request bodies over 256 KiB, results over 1,000 rows, responses over 1 MiB, or transaction reads over 65,536 entries / 8 MiB. Large native Replica fixtures seed rows through `DatabaseRuntime`.

### Measured SQL workloads (`--release`)

These figures predate the current streaming protocol and were not repeated.

Fixture: dedicated Linux Redb Replicas, 500 inserted rows (512-byte pseudo-random 62-symbol ASCII body + metadata), 1,500 updates, 100 deletes (400 live + 100 tombstones), one child process per workload. `near-frame-bound` uses 1,100 KiB of text; `beyond-frame-bound` uses 1,600 KiB of text; `beyond-session-bound` sets receiver `max_session_bytes = retained_history_bytes`. Wire bytes list sender `left_sent + left_received`; on aborted `beyond-session-bound`, the sender buffered `1,143,452` bytes into the unbounded in-process channel while the receiver received `386,041` bytes (plus `68` bytes returned) before aborting.

| Workload               | Peak RSS (KiB) | Redb bytes | Retained history (bytes) |             Wire bytes | Max frame (bytes) | Stage peak (bytes) | Time (ms) | Outcome                                   |
| ---------------------- | -------------: | ---------: | -----------------------: | ---------------------: | ----------------: | -----------------: | --------: | ----------------------------------------- |
| `cold-pull-restore`    |         17,348 |  2,306,048 |                1,015,000 |              1,031,288 |           128,098 |          1,006,888 |       475 | `ok`                                      |
| `initial-exchange`     |         16,308 |  2,306,048 |                1,015,000 |              1,143,470 |           127,978 |          1,006,888 |       612 | `ok`                                      |
| `unchanged-broad`      |         14,576 |  2,306,048 |                1,015,000 |                 58,892 |            29,433 |                  0 |       293 | `ok`                                      |
| `unchanged-selected`   |         12,308 |  2,306,048 |                1,015,000 |                     34 |                 5 |                  0 |       157 | `ok`                                      |
| `single-edit-selected` |         14,492 |  4,608,000 |                1,015,425 |                  1,365 |               710 |                718 |       396 | `ok`                                      |
| `single-edit-broad`    |         16,116 |  4,608,000 |                1,015,425 |                 60,081 |            29,433 |                718 |       491 | `ok`                                      |
| `offline-edits`        |         16,592 |  4,608,000 |                1,016,248 |                 67,661 |            29,491 |              3,529 |     1,338 | `ok`                                      |
| `near-frame-bound`     |         22,720 |  2,170,880 |                  844,771 |                845,343 |           844,670 |            844,708 |       180 | `ok`                                      |
| `beyond-frame-bound`   |         29,052 |  4,268,032 |                1,228,109 |                  1,673 |               959 |                987 |       181 | `MessageTooLarge` (1,227,051 > 1,048,576) |
| `beyond-session-bound` |         12,736 |  2,306,048 |                1,015,000 | 1,143,520 (rx 386,041) |           127,978 |            117,084 |       398 | `SessionTooLarge` (1,158,675 > 1,015,000) |

### Measured KV workloads (`--release`)

Use the KV capacity example and the focused Redb tests to measure the current transport and workload. They report wire bytes separately from durable data and retained history.

## Facades and CLI

The public facades are `ofdb-kv` for KV and `ofdb-sql` for SQL. Facades live in `db/sql` and `db/kv`; the KV implementation lives in `db/kv-store`. SQL and KV have separate client binaries, `sql-client-cli` and `kv-client-cli`, and separate server binaries, `sql-server-cli` and `kv-server-cli`. They share a publishing approach, not a data model or storage interface.

SQL-specific crate directories use `sql-*`; their Cargo package names use `ofdb-sql-*`. This includes engine, engine-automerge, engine-redb, query, schema, client, server, proto, protocol, sync, value, macros, and test. The `sql-translator` package is `ofdb-sql-translator`. Shared B-tree package names use `ofdb-btree*`, without a SQL prefix. KV implementation/support packages use `ofdb-kv-*`, with `ofdb-kv-store` distinct from the public `ofdb-kv` facade.

## Ownership boundaries

`ofdb` (in `db/`) owns SQL/KV persistence, CRDT sync, staging, batching, and cleanup through public `ofdb-sql`/`ofdb-kv` only. `of` owns domain identity, policy, catalogs, endpoint-to-Installation-Device trust, local authorization, and protocol-specific transport adapters wiring persistence owners. Generic tests belong to these owners; `of` tests authorization integration. Each Node shares one `iroh-chain` endpoint/router, with endpoint identity and locally trusted membership persisted and restored by `of`. Allowlisting is not resource authorization; pairing is not general access. Mesh messages and direct streams are distinct, with no transparent multihop database/filesystem sync claim. See [networking and synchronization](../docs/architecture.md#networking-and-synchronization).

### Apply authorization and staging

Database open, write and sync invocation require validated Installation tokens. `of` enforces token audience, scope and expiration; `ofdb` receives a caller-validated `Client` and executes without further policy checks. Dedicated native SQL Resource exchange, read-only delivery, and publication use the opened Replica's parent directory handle. The caller does not supply a staging path. Before stage creation, the owner checks that the Replica file and parent still have their original identities. Storage also checks the original Device Replica root, even when the replacement root contains the original Replica subtree. First upload and compare publication recheck the location under the destination writer lock before commit.

Dedicated file staging requires **Linux and a Replica filesystem that permits `O_TMPFILE`**. The first stage creation checks this on the actual Replica filesystem. It fails the exchange if the operation is unsupported or denied. No named file, shared store, or other staging location is used as a fallback. The kernel releases the unnamed file when the last handle closes, including on process exit. Reopen does not scan or delete sibling files. Other platforms do not support dedicated file staging. In-memory and browser SQL keep bounded memory staging; shared SQL uses its own namespace staging below.

Dedicated retirement requires Unix file identity and exclusive control of the Replica pathname and retirement marker. It cancels admitted sessions and drains the backend before removing live persistence. Cleanup checks the file identity again after probing the native lock and before unlinking. This check and unlink are not atomic against external pathname changes. A completed retirement handle cannot install another marker at a reused pathname. Publication receipts remain in the live database and are not part of stage cleanup.

KV exchanges generations and values through its own history protocol. It does not use SQL stages or replicate live database files.

Shared SQL sync staging permits at most 128 live stages and pending cleanups per process. One worker removes tables when a stage cannot acquire writer admission immediately; dropping a stage does not wait for an authorizing writer.
