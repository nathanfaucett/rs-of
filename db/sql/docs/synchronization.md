# SQL history synchronization

With `sync`, `Database::sync_changes()` returns `std::io::Result<ChangeSubscription>` for supported SQL backends. Use `changed()` to wait for wakeups, `pending()` and `acknowledge()` to track revision-backed invalidations, `merge()` to combine SQL and KV notifications, and `closed()` to observe backend closure. No synchronization runner or task starts automatically. Callers schedule history sessions and provide authorized transport, peer selection, and remote wakeups.

## History sessions

History sessions require `validated-history` (included by `wasm` and `native-stage`). SQL wire **v10** is incompatible with earlier versions. `Database::history_session().exchange(...)` uses file staging for dedicated Replicas and bounded memory staging for other stores, including browsers. It checks caller admission before applying history. On native Redb, `serve_pull` on the same interface delivers a read-only snapshot and returns its exact revision. The caller authorizes admission and supplies a transport that checks each read and send. Use a fresh transport after interruption and reconcile again; earlier complete apply batches can remain committed.

The session also receives first uploads and compare publications, looks up receipts,
and resolves uncertain publications. On browsers, replica reconciliation validates a
private stage, fences publication against local writes, and resolves any pending
operation before staging again. A receipt confirms a commit; SQL v10 completion alone
does not. Receipt records and browser journal encoding retain their existing formats.

```rust,ignore
let mut peer_changes = database.sync_changes()?;
database.history_session().exchange(
    &mut transport,
    &SessionConfig::default(),
    SyncRole::Initiator,
    || async { Ok(()) }, // use real caller admission/cancellation
).await?;
let work = peer_changes.pending();
peer_changes.acknowledge(&work);
```

Selection is not authorization. Restricted history, value, and candidate policies use the table-scoped validated APIs. The engine owns `RowReconciler` history/state capabilities; SQL sync owns protocol units and orchestration. Sessions are not globally frozen or atomic. SQL frames and apply batches are limited to 1 MiB; `max_session_bytes` defaults to 64 MiB, and transports must bound reads before buffering.

**Local notifications cannot observe remote-only commits.** Callers provide authorized remote wakeups/receive delivery or explicitly invoke both sides. Incoming apply wakes local notifications; known history settles without echo. No automatic bidirectional realtime delivery or durable peer cursor is promised.

SQL and KV re-export the same `ChangeSubscription`. Use `sql.sync_changes()?.merge(kv.sync_changes()?)` when one event stream is useful. Merged subscriptions are for observation, not selective logical mapping. Use an independent subscription for each peer and recreate it on reconnect or restart. Subscriptions do not retain storage and are not durable replay.

The committed signal covers backend clones, hosted queries, explicit transactions, conflict resolution, and incoming history. Read-only commits, identical byte writes, failed or rolled-back transactions, and replayed history are silent. Notifications are process-local coalesced invalidations and do not monitor writes outside the shared backend.
