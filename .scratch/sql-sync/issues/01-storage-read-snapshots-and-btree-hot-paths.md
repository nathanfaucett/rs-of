# 01. Split SQL storage read snapshots and remove B-tree hot-path scans

Status: ready-for-agent
Work status: resolved

Blocked by: None (can start immediately)

Spec: [Reliable, bounded, delta-first SQL synchronization](../spec.md)

## What to build

Add true read-only storage snapshots to SQL kernels so read queries and sync exports run concurrently without locking the writer or initializing catalog tables. Remove linear table scans, eager full-range materialization, quadratic write-overlay filters, per-key IndexedDB pre-reads, and the broken `ChangeSubscription::events()` stream across the B-tree persistence crates.

## Acceptance checks

- [x] Delete `ChangeSubscription::events()` (`EventStream`) from `db/btree` and `db/sync`. Keep revision-backed `changed()`, `pending()`, and `acknowledge()` intact across >128 commits and ring wraparound.
  > Verified: `rg` found zero `EventStream` or `.events()` references across `db/`, `services/`, `fs/`, `net/`, `packages/`, `apps/`. `ofdb-btree` (11 passed, including `pending_and_acknowledge_preserve_selective_invalidations_across_ring_wraparound_and_recover_after_overflow`), `ofdb-sync` (1 passed across ring wraparound, overflow, and merge), and `@ofsdk/kv` browser tests (48/48 passed).
- [x] Split `Kernel` transactions into `ReadTransaction` and `WriteTransaction`. On dedicated Redb Replicas, `Engine::read_transaction` uses `redb::Database::begin_read()` without acquiring the writer `admission` mutex, opening a `redb::WriteTransaction`, or calling `ensure()` on catalog tables; verify a concurrent local write commits while a read transaction remains open.
  > Verified: `rg` found zero `KernelTransaction` trait or alias references. `ofdb-sql-engine` (7 passed), `ofdb-sql-engine-redb` (3 passed), `ofdb-sql-engine-automerge` (38 passed, including `read_snapshots` 2/2), `ofdb-btree-redb` (`read_snapshots_and_hot_paths` 4/4), and `ofdb-sql --features "redb,sql,in-memory,native-stage"` (`catalog_cache` 3, `existing` 1, `public_contract` 2, `read_limits` 1, `shared` 3).
- [x] On IndexedDB, execute read-only transactions at one pinned revision without running `ensure_table` (`4x hasTable`), and stage multi-key write transactions without issuing one `readonly` IndexedDB transaction per mutated key.
  > Verified: `cargo check --manifest-path db/sql-wasm/Cargo.toml --target wasm32-unknown-unknown` (default and `--features sync`), `cargo check --manifest-path db/kv-wasm/Cargo.toml --target wasm32-unknown-unknown` (default and `--features sync`), `pnpm --filter @ofsdk/sql --filter @ofsdk/kv run build:wasm`, and `@ofsdk/sql` browser tests (86/86 passed, including `transaction-cost.test.ts` read-snapshot and 25-row batching assertions).
- [x] In `db/btree-redb`, open existing tables directly and match `TableError::TableDoesNotExist` instead of scanning `list_tables()` on every read/write; stream `range` reads lazily instead of collecting full-table `Vec`s upfront; and remove the duplicate `mutations.invalidations()` call in `commit_checked`.
  > Verified: `ofdb-btree-redb` (25 passed across 14 unit + `changes` 4 + `commit_invalidation` 2 + `read_limits` 1 + `read_snapshots_and_hot_paths` 4), verifying direct table opens without `list_tables()`, lazy `range` streaming, and one `mutations.invalidations()` call in `commit_checked`.
- [x] Replace linear `iter().filter(...)` write-overlay scans in `SharedWriteTransaction::range` and `btree_indexeddb::Transaction::range` with `BTreeMap::range` so $W$ writes and $R$ row reads scale in $O((W + R) \log W)$ rather than $O(W \cdot R)$.
  > Verified: `ofdb-btree-redb` `shared_write_overlay_range_uses_key_comparator_and_skips_out_of_range_writes` (including empty/inverted range guard) and `@ofsdk/sql` `transaction-cost.test.ts` (`BTreeMap::range` overlay scans).

## Scope and evidence

`db/btree`, `db/btree-redb`, `db/btree-indexeddb`, `db/sync`, `db/sql-engine`, `db/sql-engine-redb`, and `db/sql-engine-indexeddb` own these changes. Do not keep compatibility shims for `EventStream` or legacy transaction traits. Current dedicated Redb `kernel.transaction()` acquires `admission.lock_arc()` and opens `begin_write()` even for `Engine::read_transaction`, `NativeWriteTransaction::open_existing_table` calls `list_tables()` on every key lookup, and `btree-indexeddb::Transaction::stage` performs one IndexedDB `rangePage` read per key. CRDT row layout and wire sync protocols are covered in tickets 02 and 04.
