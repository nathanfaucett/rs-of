# @ofsdk/sync-sdk

For first upload of a caller-owned persistent SQL `Database`, use
`createSqlFirstUpload` from `@ofsdk/sync-sdk/browser`. Supply the verified sign-in
context, a Storage client scoped to that login, the database's local storage name,
and one stable creation key and display name. The SDK does no I/O at construction.

```ts
const upload = createSqlFirstUpload(verifiedContext, storageClient, {
  databaseName,
  creationKey,
  name,
});

// Show upload.destination and ask the User for approval before calling approve.
await upload.approve(database, signInSignal);
```

The SDK looks up the exact key and registers only after approval. It keeps the
same keyed destination on retry, stops when another SQL Resource makes first
upload uncertain, and uses the existing Storage authorization and Selection
checks. Pass an abort signal and a synchronous session fence so stale work stops
on sign-out. On `BindingSaveError`, use `hasPendingSave()` and `retrySave()` in
the original login. Retry only writes local metadata; it does not use Storage.
The SDK checks pending operations under the replica lock. An unresolved operation
blocks a competing upload, restore, merge, or established exchange. Invalid or
unreadable active metadata fails closed and is not deleted.
The binding is local-only and unversioned. Older formats are not read as bindings.
Upload never activates sync or closes the caller's database.

For fresh restore, use `createSqlRestore` with the same verified context, scoped
Storage client, local database name, and exact creation key. Call `review()` to
look up the current keyed Resource without starting a transfer. Show the returned
`destination` and call its review's `approve(database, signal)` only with consent.
A missing Resource returns `undefined`; initializing Resources and authorization or transport errors reject.

Approval requires the same Resource and a pristine local database. The SDK pulls
with read-only Storage access. An optional Application validator checks the private
SQL stage before publication. One local commit saves the restored history and the
verified binding; retained schema, deletions, or a competing binding stop it.
Restore does not activate sync or close the caller's database. It uses the same
binding format as first upload and changes no Storage data or wire protocol.

For independent current-format SQL histories, use `createSqlMerge` with the
verified context, Storage client, local database name, exact creation key, and
Application history policy. `review(database, signal)` pins a read-only Storage
snapshot, builds a private candidate, and runs the Application validator on both.
Show the returned destination. Call `approve(database, signal)` only with consent,
or call `decline()` to release the review. Neither review nor decline sends local
history or changes the live databases.

Approval checks the reviewed Resource and revisions before guarded compare-publish.
Each candidate send is fenced against later local IndexedDB commits, including from another tab.
Only the exact verified receipt permits atomic local publication of history and
the binding. Use `pending()` to show the outcome and `retry()` to resume after
reload in the original login. A fresh login to the same destination may use
`resolve()` to confirm publication or cancel that exact operation without sending
history. An absent receipt alone does not cancel it. Pending metadata has one
unversioned format; older records are neither read nor migrated. Merge never
activates sync or closes the caller's database.

`createSqlResourceSync` remains available as the lower-level exchange lifecycle
for callers that already have a Resource identity. It opens no local database
and does not start until `sync()`.

- An attach response or completed SQL exchange is not proof of publication.
  If the receipt is lost, publication is unknown. A retry uses the same Resource
  and guarded mode. A history rejection is not proof that a previous upload
  succeeded. There is no automatic fallback or retry.
- Use `mode: "established"` for a separately verified binding. It uses normal
  bidirectional exchange and must not be used to bypass a first-upload rejection.
- Concurrent calls to `sync()` on one lifecycle share one exchange. `close()`
  cancels and waits for it without closing the database. Commits already issued
  to IndexedDB can finish. Close on sign-out or account change. The lifecycle does not register Resources, grant Selection,
  persist bindings, or schedule sync on local writes.

Supply the optional synchronous `checkActive` to enforce an app-owned session or
permission fence. The SDK requires `true` before admission, after token exchange,
before handshake and SQL history sends, and before local history writes. Return
`false` when authority is missing or cannot be read. Keep login and permission
storage in the application; the SDK takes no login data through this hook.

Call `activateSqlSync` only after the User explicitly activates sync. Supply the
open database, verified sign-in context, and its Storage token capability. The
SDK reads the saved binding and checks the exact issuer, Storage base, User, and
Application. It does not ask for a Resource ID or activate on restored login.

The SDK reports status through `onStatus`, serializes exchanges on the same local
replica, and checks the binding before each exchange. It exchanges on activation,
after local commits, and on browser `online` events or `sync()`. Commits during an
exchange schedule a follow-up. Failure leaves local history available; there is
no polling. On detach, sign-out, or context replacement, close the lifecycle or
abort its signal. This stops sync and removes listeners without closing the
database or deleting its binding or data.

Wakeups cover commits in the current WASM runtime, not writes in other tabs,
workers, or remote-only changes. Use `sync()` for explicit reconciliation.
The current binding requires no Storage data or wire migration. Use `activateSqlSync` for verified bindings and `createSqlResourceSync` for explicit lower-level exchanges.

## KV and filesystem support

The browser and Node sync SDKs do not replicate KV stores or filesystems. The
`kv` methods and `fs.open` and `fs.create` reject without contacting Storage.
`fs.list` still lists remote filesystems; it does not start replication.

Use `@ofsdk/kv` and `@ofsdk/file-system` for local operations. Use
[`@ofsdk/storage-client`](../storage-client/README.md) to create or open a remote
filesystem and operate on its files. These operations do not create a local replica.
