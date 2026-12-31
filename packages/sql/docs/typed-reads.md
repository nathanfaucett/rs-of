# Typed reads

`Client.execute(sql, parser, params?)` and `Transaction.execute(sql, parser, params?)`
parse a single statement result. Use them with `SELECT` or a write with
`RETURNING`. The parser must be synchronous. Its return type determines the
array element type. Import `Row`, `RowParser`, and `ExecuteError` from either `@ofsdk/sql`
or `@ofsdk/sql/browser`. `Database` has no query methods.

The parser receives all projected columns keyed by their exact, case-sensitive
result names. Projection order does not change field meaning. Names such as
`__proto__`, `constructor`, and `prototype` remain own data properties, not
prototype changes. Names are those returned by `executeRaw`; `execute` does not
add SQL alias support to the engine. Cells retain their `SqlValue` tags. Missing
columns stay absent; SQL NULL stays `{ type: "null" }`. No values are unwrapped,
converted, or replaced with defaults.

The parser owns required fields, extra fields, nullability, renaming, conversions,
and domain checks. For example, an application can read a count without
converting it through a JavaScript number:

```ts
import { Database } from "@ofsdk/sql";

const database = await Database.inMemory();
const client = database.client();
try {
  await client.executeRaw("CREATE TABLE entries (id INTEGER PRIMARY KEY)");
  await client.executeRaw("INSERT INTO entries VALUES (1)");
  const counts = await client.execute("SELECT COUNT(*) FROM entries", (row) => {
    const cells = Object.values(row);
    if (cells.length !== 1 || cells[0]?.type !== "integer") {
      throw new TypeError("expected one tagged count");
    }
    return { count: BigInt(cells[0].value) };
  });
  console.log(counts); // [{ count: 1n }]
} finally {
  client.close();
  database.close();
}
```

To use an application schema library, pass a synchronous parser such as
`(row) => schema.parse(row)` for Zod or `(row) => v.parse(schema, row)` for
Valibot. The application supplies the library. Integers remain i64 decimal
strings, floats remain exact bit strings, blobs remain base64, and JSON retains
nested lossless tags until the
parser explicitly converts them. Text and UUID stay distinct.

Rows are parsed in result order. Zero rows return `[]` without calling the
parser, so schema-required fields are **not checked** against column metadata
for an empty result. The first parser failure rejects the entire call; no partial
array is returned and no automatic retry occurs.

`ExecuteError` extends `SqlError` (`kind: "query"`). Its `reason` is:

- `"result-count"`: execution returned zero or multiple statement results.
- `"duplicate-column"`: exact duplicate column names, even with zero rows.
- `"parser"`: the parser threw; `rowIndex` is zero-based and `cause` is the
  original thrown value. For mapping errors, `rowIndex` is `undefined`.

Use these fields, not message matching. Package-generated mapping and parser
messages contain no SQL, column names, or cell contents. **Parser causes can
contain sensitive data. Do not log them automatically.** Existing execution and
transport-validation errors are unchanged and occur before application parsing.

Result-count checks and parsing happen **after execution**. `execute` is not a
read-only guard or a pre-execution batch guard. A rejected batch or parser does
not undo completed writes. Use `executeRaw` for batches and
lossless data transfer. Neither method commits, rolls back, or closes a caller's
transaction.

## Typed reads in a transaction

Transactions use the same parser, parameters, tagged cells, and `ExecuteError`
contract as clients. They can read their own pending writes. Each execution uses
the inherited client deadline and the existing one-operation-at-a-time rule.
Parsing runs after that Query Operation; it does not extend the execution deadline.

```ts
import { Database, ExecuteError } from "@ofsdk/sql";

const database = await Database.inMemory();
const client = database.client();
try {
  await client.executeRaw("CREATE TABLE entries (id INTEGER PRIMARY KEY, text TEXT)");
  const transaction = await client.transaction();
  try {
    await transaction.executeRaw("INSERT INTO entries VALUES ($1, $2)", [
      { type: "integer", value: "1" },
      { type: "text", value: "YWJj" },
    ]);
    const entries = await transaction.execute(
      "SELECT id,text FROM entries WHERE id = :id",
      (row) => {
        if (row["id"]?.type !== "integer" || row["text"]?.type !== "text") {
          throw new TypeError("invalid entry");
        }
        return {
          recordId: BigInt(row["id"].value),
          ciphertext: row["text"].value,
        };
      },
      { id: { type: "integer", value: "1" } }
    );
    // Inferred: { recordId: bigint; ciphertext: string }[].
    console.log(entries.length);
    await transaction.commit();
  } catch (error) {
    if (error instanceof ExecuteError) {
      // Parsing/mapping did not consume the transaction or discard its writes.
      // This application chooses explicit rollback instead of continuing.
      await transaction.rollback();
    }
    throw error;
  } finally {
    // Also discards pending work if execution failed before commit.
    // A failed commit has an uncertain outcome; close does not prove rollback.
    transaction.close();
  }
} finally {
  client.close();
  database.close();
}
```

A parser failure returns no partial array. Prior work and writes from the failed
statement remain pending. The caller can continue, commit, roll back, or close.
A result-count failure also leaves the transaction open, but the whole batch has
already executed. It is not safe to assume no writes occurred or to retry it
automatically. `commit()` and `rollback()` consume the transaction; later
`execute` calls reject as closed. Closing during execution does not cancel that
execution; it releases the handle after the in-flight call settles.
