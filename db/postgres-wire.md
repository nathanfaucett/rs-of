# PostgreSQL wire service

Enable the `postgres-wire` feature to serve a Redb-backed SQL Database with
`Database::serve_postgres_wire`. The server CLI can serve the same subset.

Create a table first, because the wire subset has no schema commands. Then start the server:

```bash
cargo run -p ofdb-sql-client-cli --features redb -- --database ./example.redb --query "CREATE TABLE entries (id INTEGER PRIMARY KEY, title TEXT); INSERT INTO entries VALUES (1, 'hello')"
cargo run -p ofdb-sql-server-cli -- --database ./example.redb --postgres-wire 127.0.0.1:5432
```

In a second terminal, read the row:

```bash
psql 'host=127.0.0.1 port=5432 user=local dbname=ofdb sslmode=disable' -c 'SELECT id, title FROM entries'
```

The query returns `1 | hello`. Stop the server with Ctrl+C and delete `example.redb`.

In an application, use the SQL facade to create and migrate the schema before serving. The live
listener opens one database. All local processes with access to the port can
read and write through this subset. Use it on a trusted host.

- Simple query protocol 3.0 with UTF-8 and one statement per message.
- `SELECT column [, column ...] FROM table` and
  `INSERT INTO table (column [, column ...]) VALUES (literal [, literal ...])`.
  Use unquoted lowercase identifiers and at most 16 columns. Insert literals
  can be single-quoted text, nonnegative integers, booleans, or NULL. The
  embedded SQL engine applies the table's normal constraints and defaults.
- Result fields use PostgreSQL text format and the TEXT type. Supported values
  are text without NUL, signed integers, booleans (`t` or `f`), and SQL NULL.
- `BEGIN`, `COMMIT`, and `ROLLBACK` use an explicit SQL facade transaction. A
  statement error aborts the block. `COMMIT` on an aborted block rolls it back.
  SQLSTATE `40001` means that a concurrent commit caused a conflict and nothing
  was applied; run the transaction again. SQLSTATE `08007` means the facade could not confirm a commit outcome. A
  disconnect after a mutating request can also leave its outcome unknown.

Extended queries, authentication, TLS, other databases, schema changes,
migration commands, PostgreSQL catalogs, extensions, and synchronization
commands are outside this subset. Wire serving does not change the stored
format or require a data migration. Existing history and sync APIs remain
separate from PostgreSQL wire access.

The service accepts up to 16 connections. It limits frontend packets to 16 KiB,
each transaction to 4096 native read entries and 2 MiB of native reads, and each
result to 1 MiB of encoded data. Startup, request input, writes, and SQL facade
operations each have a five-second deadline. A connection closes after two
minutes. SQL facade deadlines do not guarantee interruption of in-progress
work or rollback of a commit.
