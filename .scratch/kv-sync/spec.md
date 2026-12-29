# Reliable, bounded KV synchronization

Status: ready-for-agent

Milestone: [Additional resource and client support](../../docs/goal.md#m4--additional-resource-and-client-support)

## Problem Statement

A User can make valid offline KV edits that never reach another Replica. Reconnect can hang, hit a frame limit for one key, or reject a large Resource before sending any data. A key with frequent edits grows expensive to read, write, and sync. Native Storage can compare every key after one edit. File System Replicas inherit these costs through metadata sync and can converge on a file whose parent directory is missing or replaced by a regular file.

This work advances M4 in [the product goal](../../docs/goal.md). KV sync runs through the Rust facade and the caller-driven browser package. Storage uses it for selected native KV Replicas. File System metadata uses it over native Iroh, signed-in Storage WebSockets, and approved direct browser connections. File bytes use the separate File System content path.

## Solution

Make every supported Resource converge across bounded sessions. Transfer complete changes and snapshots across as many frames as needed. Keep routine comparisons proportional to changed keys and new history. Keep durable progress when a connection drops. Preserve deletion, concurrent edits, authorization, and File System content binding.

Replace old wire formats, persisted document metadata, and duplicate APIs directly. Do not add migrations, protocol or document version numbers, compatibility shims, or dual implementations.

## User Stories

1. As a User, I want an offline Replica with many small edits to catch up over the same connection limits that support online editing.
2. As a User, I want a large Replica to restore and resume after a connection or process stops.
3. As a User, I want deleted data to stay deleted and a deliberate recreation to work when Device clocks differ.
4. As a User, I want File System metadata sync to keep concurrent directory and file changes accessible under a defined conflict rule.
5. As a User, I want ordinary local writes to remain responsive while history is compared or exported.
6. As an application developer, I want durable local change notifications and actionable sync errors so I can schedule work and retry safely.
7. As a Storage operator, I want routine sync to read only the affected keys and to stay within predictable memory, I/O, and wire budgets.
8. As a Resource owner, I want authorization and Selection enforced through the final publication of each batch.

## Implementation Decisions

### 1. Bound transfer and make progress across retries

- Replace the one-frame `Selection` and one-frame-per-document payloads with bounded continuations. Fix the inventory sizing loop so it always terminates across encoded-length boundaries. Use one sizing rule for all frame types and enforce the lowest effective transport limit, including adapter overhead. Align the default wire frame ceiling to `1 MiB` (accounting for adapter/envelope bytes) across Rust KV, Storage, `db/kv-wasm`, File System metadata, and `packages/sdk` `peer-frames`, and add send backpressure (`bufferedamountlow` / bounded async send pacing) in `peer-frames` so multi-frame bursts above 2 MiB wait instead of closing the `RTCDataChannel`.
- Bound discovery and transfer by bytes and item count on both peers, before building the next page or stage. Account for decoded records, working copies, document reconstruction, and recovery staging as well as wire bytes. Set explicit limits for a single supported key, change, and document. Admit local values only under a declared, achievable sync contract and report which limit was exceeded. Account for normal history growth and tombstones in that contract.
- Compare large Resources in bounded ranges. Continue across a session limit or reconnect without looping on the same prefix. Keep each continuation tied to the same Resource, peer, and compared scope. Revalidate or restart a range if its source view changes. Handle concurrent local Generation replacement after discovery: if an advertised Generation was superseded locally before export, export the newer Generation or explicitly mark a pending continuation rather than silently skipping the key. A cache miss or restart must still permit complete reconciliation.
- Validate full payloads, dependencies, and candidate values before publication. Preserve complete incoming batch atomicity. Distinguish progress through staged fragments from durable batch receipts. Check authorization and liveness at existing boundaries and through batch publication. Retain earlier committed batches and safely retry an uncertain outcome on a fresh transport.
- Expose separate errors for retryable interruption, permanent capacity limits, malformed frames, validation, and denied access. Bound retries on terminal errors. Carry the distinction through Storage and the browser packages.

### 2. Reduce discovery, replay, and storage work

- Compare the latest Generation and compact head summary before enumerating native changes. For matching histories, send no individual change hashes and do no replay work. For differing histories, use known heads as the common-case frontier and use bounded discovery for divergent or missing history. Avoid repeated linear membership scans and omit losing Generations from transfer when the peers know a newer Generation.
- Give discovery and export read-only snapshots. On dedicated Redb, the writer must be able to commit while a sync read is open. Release database handles before waiting for the next network frame. On IndexedDB, use ranged reads with byte and record limits and handle retryable revision conflicts through the same continuation rules.
- Start local mutations from one loaded document. Reuse one random non-peer-shared Automerge `ActorId` per open store handle across serialized or conflict-checked local mutations instead of allocating a new random `ActorId` on every `set` and `delete`. Apply new native changes without retaining a complete snapshot on every sync. Use one safe compaction path to prune redundant physical records. Preserve native history, heads, merge semantics, and the winning Tombstone. A replay or storage-only rewrite must cause no logical invalidation. Retained logical history may grow with edits. Measure and bound redundant physical growth separately.

### 3. Preserve Generation and commit semantics

- Make a recreated key strictly newer than its observed Tombstone even in the same millisecond or after a clock rollback or skewed import. Preserve deterministic ordering of independently created Generations. Validate a newer Generation before removing the old one. A missing dependency must leave both the value and transaction write set intact.
- Unify KV commit notifications on the physical backend commit boundary for both Redb (published synchronously under writer admission, removing duplicate signal tracking) and IndexedDB (published by the durable completion observer even after caller drop and shared across same-runtime handles). Decode ordered physical keys into `(logical_key, generation)` for `committed_invalidations` and expose logical UTF-8 keys in `@ofsdk/kv` `JsChangeEvent`. Keep a separate checkpoint for each Replica and peer. Acknowledge only work captured for a completed exchange. Leave later commits pending. Treat restart, ring overflow, invalidation gaps, and possible external writes as reasons to compare authoritative state.
- Expose selected sync to caller-driven browser KV through the existing Database and transport boundary. Track browser wakeups without recurring idle timers. Define cross-tab and worker wakeups as hints. Confirm state with a fresh transaction and use a safe fallback when a hint is lost.

### 4. Use checkpoints in production adapters

- Keep a paired checkpoint across native KV rounds for both roles under the same authorized Device and exact Resource Selection. Keep a metadata checkpoint on each side of a native File System connection. Preserve checkpoints across ordinary rounds and invalidate them on changed endpoints, scopes, or Replica lifetimes. Retain safe recovery when a signed-in Storage checkpoint is missing, consumed, or evicted.
- Keep metadata and content progress independent. File System owns path conflicts, retirement markers, Content Revision binding, and Residency. Test directory delete versus child create, parent `FileKind::File` versus child entry, and interrupted directory rename. Require a consistent, navigable view and a deterministic outcome that keeps concurrent edits recoverable, with no orphans or children under regular files. Implement the conflict rule at the File System owner boundary. Keep rejected metadata out of live reads.
- Replace whole-Replica `scan_all()` in `FileSystem::list` with bounded prefix scans and targeted retirement checks. Avoid full content reads during routine metadata apply. Reuse File System evidence for a verified, immutable Content Revision where safe. Preserve byte verification on first publication, uncertain or affected content, and explicit integrity checks. Measure File System metadata visits, physical history reads, content reads, and bytes transferred separately.

### 5. Direct replacement without versions or migrations

- Out with the old, in with the new: replace KV wire framing, File System metadata framing, KV persisted document layout, and obsolete adapter entry points directly in one cutover per owning layer.
- Delete protocol and document version constants, handshake version fields, frame version prefixes, and version-mismatch errors outright: `VERSION`, `Message::Hello { version }`, `Error::UnsupportedVersion`, `FILESYSTEM_SYNC_PROTOCOL_VERSION`, `Error::UnsupportedSyncProtocolVersion`, `METADATA_SCOPE_VERSION`, and `"format_version"`.
- Delete duplicate and superseded APIs directly instead of keeping shims or broad-only wrappers: `KvStore.change_signal`, `Database::sync_document_changes`, `ContentChanges.metadata_dirty`, and broad-only adapter calls.
- Discard and recreate existing development stores whenever persisted formats change. Do not write migrations, dual readers, or compatibility glue.

## Testing Decisions

Use the public KV `Database` exchange with two peers, the File System ordered exchange, and actual Storage and browser attachments. Reuse the capacity, ordered-frame, browser, and selected Replication tests. Use low limits for fast boundary tests and a second run with the production limits.

| Scenario                         | Acceptance                                                                                                                                                                                                                                                                                                                                                                                                                             |
| -------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Frame and inventory boundaries   | Make progress around encoded-length transitions. Sync one large supported snapshot and many small missed changes for one Generation across frames. Report a permanent error for an unsupported item. Send multi-frame bursts above 2 MiB over WebRTC `peer-frames` with backpressure and enforce the 1 MiB browser KV frame ceiling.                                                                                                   |
| Restore and reconnect            | Restore more than 65,536 keys including Tombstones. Cross the current inventory and session limits. Interrupt before apply, after commit, and before receipt. Reopen and converge without replaying committed writes or restoring deleted keys.                                                                                                                                                                                        |
| Routine and broad costs          | With 10× more unrelated keys, an established idle round reads zero documents and one edited key visits only changed-key history. For one edit on a long shared history, wire inventory work stays independent of the total prior changes. For a broad comparison of equal stores, discover summaries in bounded pages and reconstruct zero full histories. Count operation calls, bytes, peak memory, and writer wait.                 |
| Storage growth and replay        | Exercise 100 and 1,000 edits on one key, both locally and with sync after every edit. Compare physical record count, actor-table size, saved snapshot size, and retained bytes with canonical history size. Check compaction and replay after reopen. Check that a concurrent write commits while a Redb discovery read waits.                                                                                                         |
| Generation and concurrent edits  | Freeze and skew clocks. Verify delete/recreate and stale replay. Trigger a concurrent local delete and recreate between discovery and export and confirm the newer Generation syncs. Import a newer delta with a dependency gap and verify the preexisting key still reads and commits unchanged. Cover divergent maps, lists, scalars, and expiry semantics.                                                                          |
| Checkpoint and browser lifecycle | Exercise edits made on either role while idle, commits during exchange, ring overflow, dropped acknowledgements, cross-tab and worker writes, and issued commits that finish after cancellation. Verify IndexedDB `sync_changes()` feeds selective keys through `committed_invalidations()` and `@ofsdk/kv` `JsChangeEvent` exposes logical UTF-8 keys. Keep earlier complete batches and resume pending work.                         |
| File System and Storage          | Exercise native KV over exact Selection and native, signed-in, and direct File System metadata. Verify idle and one-file metadata work at the adapter boundary and bounded prefix reads in `FileSystem::list`. Check directory delete vs. child create, parent-file vs. child-create conflicts, interrupted rename, retirement markers, distinct Content Revision bindings, content bytes after restore, and revocation before commit. |

## Out of Scope

New managed browser KV service APIs, SQL changes, File System byte-transfer redesign, and global transaction atomicity across a whole sync session. Tombstone expiry and history cleanup that requires proof from all offline peers are separate work. Preserve existing expiry as read-time visibility.

## Further Notes

KV owns reconciliation and durable history. File System owns path and content rules. Storage owns Resource authorization and Selection. The SDK and native adapters own scheduling and transport. Keep public entry points where they can express these contracts, and update Rustdoc, TypeScript declarations, context docs, and generated OpenAPI if the Storage exchange contract changes.

Implement in six layered tickets under `issues/`:

1. [01. Guarantee monotonic Generations and atomic delta imports](issues/01-generation-monotonicity-and-atomic-import.md)
2. [02. Stream bounded KV continuations and enforce transport backpressure](issues/02-bounded-continuations-and-transport-backpressure.md)
3. [03. Cut discovery replay, unblock writers, and compact physical history](issues/03-discovery-summaries-read-snapshots-and-compaction.md)
4. [04. Unify durable commit signals and browser KV selective sync](issues/04-unified-commit-signals-and-browser-kv-sync.md)
5. [05. Resolve File System hierarchy conflicts and bound metadata I/O](issues/05-filesystem-hierarchy-conflicts-and-bounded-metadata.md)
6. [06. Retain paired adapter checkpoints and classify terminal sync errors](issues/06-storage-adapter-checkpoints-and-error-contracts.md)
