# 01: Read the catalog one time for each write transaction

Status: ready-for-agent

Work status: open

Blocked by: None

Spec: [Write many SQL rows fast in the browser](../spec.md)

## What to build

An app that writes many rows in one transaction does not read the unchanged catalog again for each row.

## Acceptance checks

- [ ] `INSERT`, `UPDATE`, and `DELETE` use the transaction's catalog snapshot, which includes indices and index fields.
- [ ] A test counts storage reads: after the first row, more rows in the same table cause no catalog reads. This is true for one statement with many rows, and for one statement for each row.
- [ ] Each catalog change in a transaction is visible to the next statement: create, alter, and drop of a table, and create and drop of an index.
- [ ] A rollback, a failed statement, or a concurrent transaction cannot leave an incorrect catalog in use.
- [ ] Rows that arrive through sync, and the catalog changes they bring, still give correct schemas and indices.
- [ ] `just test-rust`, Clippy, and the SQL package browser tests pass.
- [ ] Record the IndexedDB transactions for each item and the time to import 1,000 items, before and after.

## Scope and evidence

Extend the existing snapshot; see the decisions in the spec. Before the change, an item opens 52 IndexedDB transactions, and 46 read the catalog.

## Comments
