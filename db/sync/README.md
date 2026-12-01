# ofdb-sync

`ofdb-sync` provides shared committed-change subscriptions for SQL and KV. It does not contain a synchronization protocol or a runner. Each store owns its current history protocol and explicit session APIs.

Facades construct `ChangeSubscription` from the backend subscription and expose it through `Database::sync_changes()`. Use `events()` to read committed changes, `merge()` to combine SQL and KV streams, and `closed()` to observe backend closure:

```rust,ignore
let mut changes = sql.sync_changes()?.merge(kv.sync_changes()?);
let events = changes.events();
```

Each event is delivered once per subscription in generation order. Use an independent subscription for each peer and recreate it on reconnect or restart. Subscriptions do not retain storage, monitor independently opened backends, or provide durable replay. Local subscriptions cannot observe remote-only commits; callers must provide authorized remote wakeups or explicitly invoke history reconciliation.

No task or synchronization session starts automatically. The caller supplies transport, peer selection, authorization, scheduling, and remote delivery. Query handles can retain storage after `Database` is dropped, so close those handles when relying on backend closure.
