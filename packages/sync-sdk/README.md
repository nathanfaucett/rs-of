# @ofsdk/sync-sdk

Use `watchSqlNamedSync` from `@ofsdk/sync-sdk/browser` to keep a named SQL
database synchronized for one verified session. It returns a handle immediately.

```ts
const watch = watchSqlNamedSync(database, verifiedContext, storage, {
  databaseName,
  creationKey: databaseName,
  name,
  records,
  validate,
  signal,
  onStatus,
  onLocalChange,
});

// Detach before closing the app-owned database.
await watch.close();
```

Failures report the original `Error`, or an `Error` with the thrown value as its `cause`.
Cancellation is not a failure. The watcher reports `connecting` during lookup and `idle` when both copies are
empty. Local commits, `online`, `focus`, `pageshow`, and visibility changes to
`visible` wake sync before and after attachment. There is no timer. `onLocalChange`
reports durable changes in the current WASM runtime, including incoming history
applied locally. Abort or close stops sync without closing or deleting the database.

Use `createSqlNamedSync` for a single attachment attempt. It looks up the exact
creation key in the current User/Application namespace and runs first upload,
restore, or merge before starting active sync. It returns no active sync when
both copies are empty. Neither interface changes stored formats or the wire protocol.

For lower-level, explicit first upload of a caller-owned persistent SQL `Database`, use
`createSqlFirstUpload` from `@ofsdk/sync-sdk/browser`. Supply the verified sign-in
context, a Storage client scoped to that login, the database's local storage name,
and one stable creation key and display name. The SDK does no I/O at construction.

```ts
const upload = createSqlFirstUpload(verifiedContext, storageClient, {
  databaseName,
  creationKey,
  name,
});

// Call after the application has consent to synchronize this namespace.
await upload.approve(database, signInSignal);
```

The SDK looks up the exact key in the current User/Application namespace and
registers only after approval. The local database stores no User, Application, or
Resource binding. A later sign-in resolves the same local database name in that
session's namespace. Pass an abort signal and a synchronous session fence so stale
work stops on sign-out. An unresolved publication blocks a competing upload,
restore, merge, or established exchange only for the same local database and
named destination. Upload never activates sync or closes
the caller's database.

For fresh restore, use `createSqlRestore` with the same verified context, scoped
Storage client, local database name, and exact creation key. Call `review()` to
look up the current keyed Resource without starting a transfer. Call the review's `approve(database, signal)` with application consent.
A missing Resource returns `undefined`; initializing Resources and authorization or transport errors reject.

Approval requires the same Resource and a pristine local database. The SDK pulls
with read-only Storage access. An optional Application validator checks the private
SQL stage before publication. One local commit saves the restored history and a local-only completion marker;
retained schema or deletions stop it. The marker contains no User, Application,
or Resource identity. Restore does not activate sync or close the caller's
database, and it changes no Storage data or wire protocol.

For independent current-format SQL histories, use `createSqlMerge` with the
verified context, Storage client, local database name, exact creation key, and
Application history policy. `review(database, signal)` pins a read-only Storage
snapshot, builds a private candidate, and runs the Application validator on both.
Call `approve(database, signal)` with application consent,
or call `decline()` to release the review. Neither review nor decline sends local
history or changes the live databases.

Approval checks the reviewed Resource and revisions before compare-publish.
Each candidate send is fenced against later local IndexedDB commits, including from another tab.
Only the exact Storage receipt and the original local history revision permit
local publication. Use `await pending()` to inspect the outcome and `retry()` to check
the receipt and finish the local save for the same login and Resource. Recovery
never resends history. A replacement login cannot replay or clear the operation.
If Storage cannot confirm the receipt or local history has changed, the SDK
reports an error and keeps the candidate. If the exact receipt never becomes
available, the affected destination remains blocked. There is no supported
retirement or resend: a missing receipt does not prove Storage rejected the
publication. Local data and sync to other named destinations remain available.
New recovery records use an IndexedDB journal. On retry, the SDK migrates the
previous version’s destination-scoped record and candidate. It ignores retired
unscoped records. Close old app tabs before upgrading because they still use
Web Locks and can exchange concurrently with this version. Merge never activates
sync or closes the caller's database.

`createSqlResourceSync` remains available as the lower-level exchange lifecycle
for callers that already have a Resource identity. It opens no local database
and does not start until `sync()`.

- An attach response or completed SQL exchange is not proof of publication.
  If the receipt is lost, publication is unknown. A retry checks the exact receipt
  on the same Resource and does not resend history. A history rejection is not
  proof that a previous upload succeeded. There is no automatic fallback or retry.
- Use `mode: "established"` only after resolving an existing Resource identity.
  It uses normal bidirectional exchange and must not bypass a first-upload rejection.
- Concurrent calls to `sync()` on one lifecycle share one exchange. `close()`
  cancels and waits for it without closing the database. Commits already issued
  to IndexedDB can finish. Close on sign-out or account change. The lifecycle does not register Resources, persist bindings, or schedule sync on local writes.

Supply the optional synchronous `checkActive` to enforce an app-owned session or
permission fence. The SDK requires `true` before admission, after token exchange,
before handshake and SQL history sends, and before local history writes. Return
`false` when authority is missing or cannot be read. Keep login and permission
storage in the application; the SDK takes no login data through this hook.

Call `activateSqlSync` with the open database, verified sign-in context, its
Storage client, and the same `creationKey`. The SDK resolves that key under the
current session's namespace; it does not read or save a local User or Resource
binding or accept a Resource ID from the Application.

The SDK reports status through `onStatus`. It does not require Web Locks or an
application-level mutex. It exchanges on activation, after local commits, and on
browser `online` events or `sync()`. Commits during an exchange schedule a
follow-up. Failure leaves local history available; there is
no polling. On page teardown, sign-out, or context replacement, close the lifecycle or
abort its signal. This stops sync and removes listeners without closing the
database or deleting local data.

Wakeups cover commits in the current WASM runtime, not writes in other tabs,
workers, or remote-only changes. Use `sync()` for explicit reconciliation.
Legacy local binding tags are ignored. No Storage data or wire migration is needed. Use `activateSqlSync` for name-based lookup and `createSqlResourceSync` for explicit lower-level exchanges.

## KV and filesystem support

The browser and Node sync SDKs do not replicate KV stores or filesystems. The
`kv` methods and `fs.open` and `fs.create` reject without contacting Storage.
`fs.list` still lists remote filesystems; it does not start replication.

Use `@ofsdk/kv` and `@ofsdk/file-system` for local operations. Use
[`@ofsdk/storage-client`](../storage-client/README.md) to create or open a remote
filesystem and operate on its files. These operations do not create a local replica.
