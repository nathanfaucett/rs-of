# 01. Split SQL storage read snapshots and remove B-tree hot-path scans

Status: ready-for-agent

Blocked by: None (can start immediately)

Spec: [Reliable, bounded, delta-first SQL synchronization](../spec.md)

## What to build

Add true read-only storage snapshots to SQL kernels so read queries and sync exports run concurrently without locking the writer or initializing catalog tables. Remove linear table scans, eager full-range materialization, quadratic write-overlay filters, per-key IndexedDB pre-reads, and the broken `ChangeSubscription::events()` stream across the B-tree persistence crates.

## Acceptance checks

- [ ] Delete `ChangeSubscription::events()` (`EventStream`) from `db/btree` and `db/sync`. Keep revision-backed `changed()`, `pending()`, and `acknowledge()` intact across >128 commits and ring wraparound.
- [ ] Split `Kernel` transactions into `ReadTransaction` and `WriteTransaction`. On dedicated Redb Replicas, `Engine::read_transaction` uses `redb::Database::begin_read()` without acquiring the writer `admission` mutex, opening a `redb::WriteTransaction`, or calling `ensure()` on catalog tables; verify a concurrent local write commits while a read transaction remains open.
- [ ] On IndexedDB, execute read-only transactions at one pinned revision without running `ensure_table` (`4x hasTable`), and stage multi-key write transactions without issuing one `readonly` IndexedDB transaction per mutated key.
- [ ] In `db/btree-redb`, open existing tables directly and match `TableError::TableDoesNotExist` instead of scanning `list_tables()` on every read/write; stream `range` reads lazily instead of collecting full-table `Vec`s upfront; and remove the duplicate `mutations.invalidations()` call in `commit_checked`.
- [ ] Replace linear `iter().filter(...)` write-overlay scans in `SharedWriteTransaction::range` and `btree_indexeddb::Transaction::range` with `BTreeMap::range` so $W$ writes and $R$ row reads scale in $O((W + R) \log W)$ rather than $O(W \cdot R)$.

## Scope and evidence

`db/btree`, `db/btree-redb`, `db/btree-indexeddb`, `db/sync`, `db/sql-engine`, `db/sql-engine-redb`, and `db/sql-engine-indexeddb` own these changes. Do not keep compatibility shims for `EventStream` or legacy transaction traits. Current dedicated Redb `kernel.transaction()` acquires `admission.lock_arc()` and opens `begin_write()` even for `Engine::read_transaction`, `NativeWriteTransaction::open_existing_table` calls `list_tables()` on every key lookup, and `btree-indexeddb::Transaction::stage` performs one IndexedDB `rangePage` read per key. CRDT row layout and wire sync protocols are covered in tickets 02 and 04.
