# ofdb-sync

Shared synchronization framing and exchange. See [db/kv](../kv/README.md) for the consumer.

## First check

Use Linux and the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p ofdb-kv --features redb,sync --test sync_capacity
```

The tests check bounded history exchange between disposable KV databases.

## Reference

`ofdb-sync` provides shared committed-change subscriptions for SQL and KV. It does not contain a synchronization protocol or a runner. Each store owns its current history protocol and explicit session APIs.

Facades construct `ChangeSubscription` from the backend subscription and expose it through `Database::sync_changes()`. Use `changed()` to wait for coalesced commit wakeups, `pending()` and `acknowledge()` to read and confirm revision-backed invalidations, `merge()` to combine SQL and KV subscriptions, and `closed()` to observe backend closure:

```rust,ignore
let mut changes = sql.sync_changes()?.merge(kv.sync_changes()?);
let work = changes.pending();
// Reconcile pending invalidations, then acknowledge:
changes.acknowledge(&work);
```

Each consumer tracks its own revision cursor independently. Use an independent subscription for each peer and recreate it on reconnect or restart. Subscriptions do not retain storage, monitor independently opened backends, or provide durable replay. Local subscriptions cannot observe remote-only commits; callers must provide authorized remote wakeups or explicitly invoke history reconciliation.

No task or synchronization session starts automatically. The caller supplies transport, peer selection, authorization, scheduling, and remote delivery. Query handles can retain storage after `Database` is dropped, so close those handles when relying on backend closure.
