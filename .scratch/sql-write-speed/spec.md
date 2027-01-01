# Write many SQL rows fast in the browser

Status: ready-for-agent

Work status: resolved

Milestone: M2 (offline applications) in the [product goal](../../docs/goal.md)

## Problem Statement

A User who imports 1,000 items into Password Manager waits about 27 seconds. The page shows progress, but the import is slow. The time grows with the number of items.

Almost all of the time is in SQL writes. Each item opens 52 IndexedDB transactions, and 46 of them read the table catalog again. The catalog does not change during the import.

## Solution

Read the catalog one time for each SQL write transaction, and read it again only after it changes. Then measure the import again and remove the next largest cost.

## User Stories

1. As a User, I want a large import to finish fast, so that I can move to Password Manager without a long wait.
2. As a User of any app on the SQL library, I want a batch of writes to be fast, so that large changes do not block my work.
3. As an application developer, I want a schema change inside a transaction to be visible at once, so that faster writes stay correct.

## Implementation Decisions

- The fix belongs in the SQL engine. The app cannot fix it: 100 rows in one `INSERT` removed only 2 of the 52 transactions.
- The engine already keeps a `CatalogSnapshot` for each transaction, but only `SELECT` and the conflict checks use it. `INSERT`, `UPDATE`, and `DELETE` read the schema and indices from storage.
- A batch that is not read-only clears the snapshot before each statement. Clear it only when the catalog changes.
- The snapshot has no indices or index fields. Writes need these too.
- Extend this snapshot. Do not add a second cache.
- Keep the snapshot inside one transaction. Do not share it between transactions.
- Do not change SQL results, the persisted format, or the sync protocol.

## Testing Decisions

- Test through the public SQL interface. `db/sql/tests/catalog_cache.rs` already covers rollback, concurrent snapshots, and reads of own changes for `SELECT`.
- Count storage reads, because time changes with machine load.
- Measure the import in a production build, in headless Chromium, on a machine with low load.

## Out of Scope

- Changes to the import page or its progress.
- A cache that stays between transactions.
- PostgreSQL and libSQL backends.

## Evidence

2026-12-31, production build, headless Chromium, 1,000 logins, empty vault. The machine was shared, so times vary.

- Import: 26.5 to 33 seconds, about 27 ms for each item. Parse and encryption take less than 0.1 second in total.
- 100 items: 5,204 IndexedDB transactions. About half of the time is idle wait for IndexedDB.

The cause comes from this profile and from the source. No fix was tried, so the gain is not known.

## Result

Both tickets are resolved. The engine reuses the transaction catalog, validates inserts during the row load and checks live and deleted unique claims in one scan. The final production build imported 1,000 logins in about 3 seconds in the back-to-back check. See [catalog validation](issues/01-read-the-catalog-once.md) and [import measurements](issues/02-import-in-ten-seconds.md) for load, tests and limits.
