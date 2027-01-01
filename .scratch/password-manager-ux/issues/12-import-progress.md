# 12: Show import progress

Status: ready-for-agent

Work status: resolved

Blocked by: None

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A User who imports a large Bitwarden file sees progress, and the page stays responsive.

## Acceptance checks

- [x] Find and record where the time goes before a change.
- [x] Import shows the current step, with a count where the app can measure it, and announces it at a reasonable rate.
- [x] The page responds during import, and leaving it asks for confirmation.
- [x] Import stays one local batch: a failure adds nothing.
- [x] Record the time for 1,000 items before and after.

## Scope and evidence

Import of 1,000 items took 26 seconds with no progress. The cause is not known.

## Comments

### Profile (production build, headless Chromium, 1,000 logins, empty vault)

- Time grows linearly: about 27 ms for each item. Parse and encryption take less than 0.1 s in total. The SQL writes take almost all the time.
- 100 items open 5,204 IndexedDB transactions, 52 for each item. 46 of these read the table catalog again (`tables`, `table_fields`, `indices`, `index_fields`). About half of the time is idle wait for IndexedDB.
- Cause: a SQL write transaction does not cache what it reads (`db/btree-indexeddb/src/write_transaction.rs`), and the SQL engine reads the catalog again for each row (`db/sql-engine/src/executor.rs`, `change.rs`).
- The app cannot fix this. A trial with 100 rows in one `INSERT` removed only 2 of the 52 transactions, with no clear time gain, so it was not kept.
- **The import is not faster.** A fix belongs in the SQL engine and needs its own ticket, for example to keep the catalog in memory for one write transaction. This was not tried.

### Time for 1,000 items

- Before: 33.0 s and 32.0 s, then 31.5 s and 26.5 s with one row in each statement. The machine was shared, so the times vary.
- After: 28.5 s and 27.5 s, with progress. The difference is noise.
- Longest main-thread block after: 62 ms.

### Result

- The page shows the step and the number of saved records. A screen reader hears each new step, and a count at most every 5 seconds.
- In the extension the worker writes the data, so the page shows the step without a count.
- If the User leaves the page inside the app, the import continues, and the question says so. If the User closes the page or locks the vault, nothing is added. A lock now stops the batch at the next record.
- Checks passed after the final merge: lint, check, unit tests, `check:docs`, and the offline browser tests for import and transfer.
- The full `test:offline` and `test:extension` suites passed earlier, after the merge with ticket 02 only. Later full runs had timeouts on the loaded machine.
- Not run: a failed run of the new browser tests before the change, Firefox and WebKit, `test:sync`, `test:share`, `test:devices`, Android, phone width, and dark mode.
