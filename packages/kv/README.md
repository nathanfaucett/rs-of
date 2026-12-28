# @ofsdk/kv

See the [browser persistence handle conventions](../README.md#browser-persistence-handles).

Private workspace TypeScript wrapper for browser key-value storage over
IndexedDB. The KV-only WASM module is built from `db/kv-wasm`. No SQL artifact is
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

```ts
import { Database } from "@ofsdk/kv";

const database = await Database.open("settings");
const client = database.client();

await client.set("theme", "dark");
const theme = await client.get("theme");

const transaction = await client.transaction();
await transaction.set("language", "en");
await transaction.commit();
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
package), `kind: "timeout"`, and `outcome: "unknown"`. A `CommitError` with
`outcome === "unknown"` means the caller must reread the stored value to determine
what persisted. Do not assume rollback; the write may have completed. The browser
can finish the commit after the deadline and notify subscribers in the same Wasm
runtime. Reopen the database and compare the stored value with the intended value.
Keep the draft and its key while the result remains uncertain. A read of the old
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
back. `syncChanges()` observes local durable commits, including incoming history.
Read each event with `nextEvent()` or wait for one with `waitForChanges()`.
Call `close()` to release the subscription. A pending `waitForChanges()` returns
`false` when closed. `syncChanges()` delivers a wakeup signal, not an incremental record payload. Each event carries only a table and key hint; the caller must reread the stored value through a `Client` to determine what changed. The generation is local to the stream. Free each event after reading it. Use the caller-owned history exchange to reconcile with a peer. The subscription does not
notify for writes from other Wasm runtimes, such as another tab or worker, or
for writes that occur only on a remote peer. Callers schedule another session. After a possible missed write, run an
explicit exchange to reconcile the full database. A fresh transaction can read
externally committed values. The Storage SQL WebSocket is not a KV transport.

An approved SDK `PeerConnection` already satisfies `SyncTransport`. Pass it as
`database.synchronizeHistory(connection, connection.role)`. The app selects the
database and the connection
scope. Close the connection after the exchange. Use a new connection to reconcile
after offline writes or a restart; no change subscription is required.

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
