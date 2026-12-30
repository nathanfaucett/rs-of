# @ofsdk/kv

See the [browser persistence handle conventions](../README.md#browser-persistence-handles).

Private workspace TypeScript wrapper for browser key-value storage over
IndexedDB. Reads use bounded key ranges at a pinned revision. The KV-only WASM module is built from `db/kv-wasm`. No SQL artifact is
required. This package is not published to npm.

The package root uses the ESM build. `@ofsdk/kv/browser` uses the browser bundle.
Both load the same package-local `ofdb_kv_wasm` module.

## Main exports

- `Database` opens a named database, creates clients, and exchanges KV history with an authorized peer.
- `Client` reads, writes, scans, and starts transactions.
- `Transaction` holds operations until `commit()` or `rollback()`.

The package also exports error, value, and committed-change subscription types. See
[`src/index.ts`](src/index.ts) for the complete export list.

## Usage

Run the [build](#build-and-checks) from the repository root. Use a disposable browser origin with IndexedDB.

```ts
import { Database } from "@ofsdk/kv";

const database = await Database.open("settings");
const client = database.client();

try {
  await client.set("theme", "dark");
  console.log(await client.get("theme")); // "dark"
} finally {
  client.close();
  database.close();
}
```

`KvValue` is plain JSON, not a tagged SQL cell. `set` accepts an optional expiry timestamp in
Unix epoch milliseconds as a safe integer. Once admitted, `commit()` and `rollback()` consume the transaction, even on
failure. Calls on a consumed transaction reject with `kind: "rejected"`.
An overlapping operation also rejects with `kind: "rejected"` and leaves the
transaction open.

Reads and scans hide expired and deleted values. A write after deletion starts a
new generation. A stale write transaction fails commit with `kind: "rejected"`
and publishes none of its writes. Start a fresh transaction before retrying.

A commit deadline rejects with `CommitError` (a subclass of `Error` from this
package), `kind: "timeout"`, and `outcome: "unknown"`. The browser can finish
the commit after the deadline and notify subscribers in the same Wasm runtime.
Reopen the database and compare the stored value with the intended value. Keep
the draft and its key while the result remains uncertain. A read of the old
value while the write can still finish does not prove rollback.

## Browser synchronization

Call `database.synchronizeHistory(transport, role)` once on each peer over
an ordered, bidirectional connection. One peer uses `"initiator"` and the
other uses `"responder"`. A `SyncTransport` sends and receives one opaque
`Uint8Array` frame per call. Rust runs the same KV history protocol as native peers.
It reconciles offline edits and deletions and applies complete incoming batches
atomically.

The caller supplies the transport, authorizes the peer, and schedules each session.
The required synchronous `transport.canApply()` guard can stop sends and later applies. Omission rejects before transport use. Use `() => true` only for an explicit liveness-only decision. Close failed or
cancelled transports to release any pending receive; committed batches are not rolled
back. Schedule a new exchange to reconcile after a possible missed write.

For a selected exchange, keep one `database.syncChanges()` subscription per
peer. Capture work with `await changes.pending()` and pass it as the third
argument to `synchronizeHistory` with the same database handle. Each peer supplies
its own work. Acknowledge it with `changes.acknowledge(work)` after success,
then call `work.free()`. A failed exchange leaves the work pending. A successful
acknowledgement advances only through the captured commits.

First use, ring overflow, or an unexplained IndexedDB revision selects all keys.
`work.all` indicates broad work and `work.keys` lists selected logical keys.
Pass `true` to `pending()` to force broad comparison. Schedule an exchange after
resume or reconnect to check for missed hints, and when the remote peer has work.

## Local change notifications

`syncChanges()` wakes callers after durable commits, including incoming history.
`event.key` is a logical UTF-8 string that you can pass to `Client.get`. An
undefined key requests a broad reread. Tab and worker commits give broad hints
only. Confirm the value with a fresh read. Reading events does not advance the
peer's exchange checkpoint.

```ts
import { Database } from "@ofsdk/kv";

async function rereadAfterCommit(name: string, key: string, signal: AbortSignal) {
  const database = await Database.open(name);
  const client = database.client();
  const changes = database.syncChanges();
  const close = () => changes.close();
  signal.addEventListener("abort", close, { once: true });
  try {
    if (signal.aborted || !(await changes.waitForChanges())) return;
    const event = await changes.nextEvent();
    try {
      return await client.get(event?.key ?? key);
    } finally {
      event?.free();
    }
  } finally {
    signal.removeEventListener("abort", close);
    changes.close();
    client.close();
    database.close();
  }
}
```

Free each event after reading it. Close the subscription when observation ends.
A pending `waitForChanges()` uses no idle timers and returns `false` on close.
Finish the current read or wait before starting another subscription operation.

## SDK peer connections

An approved SDK `PeerConnection` already satisfies `SyncTransport`. Pass it as
`database.synchronizeHistory(connection, connection.role)`. The app selects the
database and the connection
scope. Close the connection after the exchange. Use a new connection to reconcile
after offline writes or a restart; no change subscription is required.
The Storage SQL WebSocket uses the SQL protocol.

## Build and checks

Run from the repository root:

```sh
pnpm install --frozen-lockfile
pnpm --filter @ofsdk/kv run build
pnpm --filter @ofsdk/kv run check
pnpm --filter @ofsdk/kv run lint
pnpm exec playwright install chromium
pnpm --filter @ofsdk/kv test
```

`build` generates the WASM module and the TypeScript and browser outputs.
The Chromium tests use real IndexedDB and `MessageChannel` for both entry points,
from the workspace build and an offline tarball install. The packed check also
type-checks both entry points against the installed declarations.

## Related

- [Rust KV crate](../../db/kv/README.md)
- [Package index](../README.md)

## Error handling

Import `Error` from `@ofsdk/kv` (alias it as `KvError` to avoid shadowing the
global `Error`). Use the error `kind` field to distinguish failures such as `validation`,
`rejected`, `unsupported`, `limit-exceeded`, and `storage`. Do not parse messages.
