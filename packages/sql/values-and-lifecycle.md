# SQL values and handle lifecycle

## Lossless values

Parameters and results use the existing owner codec,
`ofdb_value::{parse_value, encode_value}`. SQL does not implement another Rust codec.
The TS boundary validates input and output; Rust validates parameters again.
Plain values, unknown fields/tags, malformed payloads, overflow, and undefined
values are rejected, not coerced. The SQL engine still checks schema constraints.

| `type`    | `value`                                                                                 |
| --------- | --------------------------------------------------------------------------------------- |
| `null`    | Omit this field entirely                                                                |
| `bool`    | Boolean                                                                                 |
| `integer` | Signed i64 decimal string, e.g. `"-9223372036854775808"`                                |
| `float`   | Exact IEEE-754 bits: 16 hexadecimal digits, e.g. `"8000000000000000"` for negative zero |
| `text`    | String, including empty or base64-looking text                                          |
| `blob`    | Standard padded base64 string, including `""` for empty bytes                           |
| `uuid`    | Hyphenated UUID string; output is canonical lowercase                                   |
| `type`    | `Null`, `Type`, `Uuid`, `Bool`, `Integer`, `Float`, `Text`, `Json`, or `Blob`           |
| `json`    | A tagged `JsonValue`, described below                                                   |

`JsonValue` uses `{type:"null"}`, `{type:"bool",value:boolean}`,
`{type:"string",value:string}`, `{type:"i64",value:decimalString}`,
`{type:"u64",value:decimalString}`, `{type:"f64",value:hexBits}`,
`{type:"array",value:JsonValue[]}`, or
`{type:"object",value:{[key:string]:JsonValue}}`. Numbers nested in JSON never pass
through a JS number. Object keys, including `$number`, remain ordinary keys. This
is the KV owner's collision-free tagged JSON format, **not** the SQL CLI's
`$number` shorthand. Output normalizes representations; it preserves values and
types, not the input spelling of numbers or UUIDs. The transport accepts all
float bit patterns; database arithmetic is not a bit-preservation operation.

## Ownership and commit outcomes

Use `Database.onCommit` for coalesced wakeups after IndexedDB confirms a change.
Use `Database.onLocalCommit` to observe only writes made by a client of this
store, for example to schedule an upload.
Subscribe before the first view read and reread current data on wakeup. The same
store wakes across tabs and workers that share browser storage. Notices carry
no SQL payloads. The reader checks the stored revision at subscription, on
wakeup, and on page focus, page show, or return to a visible tab. Rollback,
failed persistence, and unchanged transactions leave the revision unchanged.
Call the returned function to unsubscribe. Closing the database stops its
subscriptions. Independently owned clients can still read and write. Workers
can call `checkForCommits()` on a host wake event to check for missed notices.

For a view that stays open, keep the subscription and handles together:

```ts
import { Database, type Result } from "@ofsdk/sql";

async function watchView(name: string, render: (rows: Result[]) => void) {
  const db = await Database.open(name);
  const client = db.client();
  let active = true;
  const refresh = async () => {
    const rows = await client.executeRaw("SELECT id FROM items");
    if (active) render(rows);
  };
  const stop = db.onCommit(() => void refresh().catch(console.error));
  const close = () => {
    active = false;
    stop();
    client.close();
    db.close();
  };
  try {
    await refresh();
    return close;
  } catch (error) {
    close();
    throw error;
  }
}
```

Call the returned close function when the view ends.

`Database.list()` returns every database name stored on the origin, including those of
other apps. `Database.delete(name)` removes one database with its synchronization
state. Close its handles in every tab first, because they stop working. It rejects while
the outcome of a publication is unknown, because the deletion would lose that write.

- Each database, client, clone, deadline client, and transaction is an owned
  handle. Close each handle in `finally`. `close()` is idempotent.
- A database can close while its clients remain usable. A client can close while
  its independently owned transactions or clones remain usable.
- Closing rejects new operations immediately. An in-flight call retains its Rust
  handle until it settles, then releases it. Closing does not cancel that call.
- A transaction permits one operation at a time. Concurrent execute, commit, or
  rollback attempts reject with a busy error, without consuming the transaction.
- `commit()` and `rollback()` consume the transaction once started, including on
  failure. Reuse rejects as closed. Closing an uncommitted transaction discards its
  pending writes; it does not commit them.
- Resolved `commit()` means the native IndexedDB transaction completed. A started
  commit that rejects, except with a `conflict`, throws `CommitError` with `outcome: "unknown"` and an
  underlying `cause`. Reopen and read before retrying. Timeout, page termination,
  or a lost completion callback is not proof of rollback. Other operations throw
  `SqlError`; raw WASM failures currently use its `internal` category.
- The page can stop after native commit but before the caller sees completion.
  No API can report an outcome to a page that no longer exists.
