# 04. Unify durable commit signals and browser KV selective sync

Status: ready-for-agent

Work status: resolved

Blocked by: [02. Stream bounded KV continuations and enforce transport backpressure](02-bounded-continuations-and-transport-backpressure.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Reliable, bounded KV synchronization](../spec.md)

## What to build

Provide one durable KV commit notification boundary across Redb and IndexedDB, expose logical UTF-8 keys and event-driven waits without idle polling in `@ofsdk/kv`, wake same-origin tabs and workers with reread hints, and support caller-driven selected sync in `@ofsdk/kv`.

## Acceptance checks

- [ ] Redb KV uses `RedbBTree.changes` published synchronously under writer admission, IndexedDB KV uses `btree_indexeddb::Database.changes` published by the durable completion observer (even if the caller drops the commit future) and shared across same-runtime handles, and `KvStore.change_signal`, `Database::sync_document_changes`, and `ContentChanges.metadata_dirty` are deleted.
- [ ] `Database::committed_invalidations` decodes ordered physical `DocumentChangeKey` records for the backend table on both Redb and IndexedDB into exact `KvInvalidation::Generation` entries, promoting to `All` only on ring overflow, gaps, or unknown keys.
- [ ] In Chromium, `@ofsdk/kv` `KvChangeSubscription` yields logical UTF-8 keys usable directly with `Client.get`, runs zero recurring timers while idle, settles on `close()`, delivers cross-tab and worker commit wakeup hints (ignoring aborts and conflicts, confirmed via fresh reads), and supports selected `Database` history exchange with explicit post-exchange acknowledgement.
- [ ] Rustdoc, TypeScript declarations, `db/kv/README.md`, `db/design.md`, and `packages/kv/README.md` match the unified signal, ranged IndexedDB transactions, and caller-driven selected sync contract with no legacy API shims or stale whole-database copy claims.

## Scope and evidence

Owns `db/kv/src/database.rs`, `db/kv-store/src/store.rs`, `db/btree-indexeddb`, `db/kv-wasm`, `packages/kv`, and deletion of `sync_document_changes` and `metadata_dirty` in `fs/file-system/src/file_system/content_changes.rs`. No migrations, no versions, out with the old in with the new: delete superseded methods, duplicate signals, and broad-only shims directly. Non-goals: new managed Storage HTTP/WebSocket KV sync routes.

Current Redb publishes `KvStore.change_signal` after releasing writer admission while `RedbBTree.changes` is unused. IndexedDB `sync_changes()` emits physical `DocumentChangeKey` bytes under table `"ofdb-kv"` while `committed_invalidations` expects table `""` and `DocumentId`, degrading every IndexedDB commit to `KvInvalidation::All` and exposing raw physical key bytes in `JsChangeEvent::key()`. Idle `db/kv-wasm` waits poll `sleep(Duration::ZERO)`.
