# 01: Read the catalog one time for each write transaction

Status: ready-for-agent

Work status: resolved

Blocked by: None

Spec: [Write many SQL rows fast in the browser](../spec.md)

## What to build

An app that writes many rows in one transaction does not read the unchanged catalog again for each row.

## Acceptance checks

- [x] `INSERT`, `UPDATE`, and `DELETE` use the transaction's catalog snapshot, which includes indices and index fields.
- [x] A test counts storage reads: after the first row, more rows in the same table cause no catalog reads. This is true for one statement with many rows, and for one statement for each row.
- [x] Each catalog change in a transaction is visible to the next statement: create, alter, and drop of a table, and create and drop of an index.
- [x] A rollback, a failed statement, or a concurrent transaction cannot leave an incorrect catalog in use.
- [x] Rows that arrive through sync, and the catalog changes they bring, still give correct schemas and indices.
- [x] `just test-rust`, Clippy, and the SQL package browser tests pass.
- [x] Record the IndexedDB transactions for each item and the time to import 1,000 items, before and after.

## Scope and evidence

Extend the existing snapshot; see the decisions in the spec. Before the change, an item opens 52 IndexedDB transactions, and 46 read the catalog.

## Comments

2027-01-01. The SQL transaction now keeps live table and field definitions, drop history and, on first write, both index catalogs. DDL discards the snapshot. The codec uses that snapshot during row and index maintenance. Sync retains its own transaction. No persisted format or protocol changed.

Storage counters show one scan of each catalog on first insert and none for later writes. The tests cover mixed statements, DDL, rollback, failed writes, concurrent snapshots and conflict handling. All 99 SQL browser tests passed, including direct sync. SQL type checks and lint passed.

Production Chromium, 1,000 synthetic logins in a new vault, click to completion. Before the change the browser opened 52,003 IndexedDB transactions (52.003 per item) in 176.45 s under load. A second baseline took 101.07 s with one-minute load 7.72 to 12.30. After this ticket it opened 6,007 (6.007 per item) in 28.24, 26.67 and 18.91 s at load 20.95 to 21.05. Each total includes two metadata reads and one commit. Load varied, so use read counts for comparisons. See [ticket 02](02-import-in-ten-seconds.md) for final results.

Final validation passed with `just test-rust`, `just clippy`, Rust formatting, SQL build, type checks, lint and all 99 Chromium tests. The engine keeps the transaction on the heap to bound the size of caller futures. The index test codec uses the new mutation mode.
