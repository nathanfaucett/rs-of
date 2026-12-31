# 04 — Logger cannot save an Entry with an image during direct sync

Status: needs-triage
Work status: open

Found during [verified documentation](../../documentation/spec.md).

**User outcome** — A User can save an Entry while direct sync runs.

## Current evidence

On Linux x86-64, `pnpm --filter @ofsdk/logger test:devices` passes 12 of 13 cases. "direct Logger sync delivers image content to an approved device" failed in each of six runs, also when it ran alone. CI does not run this suite.

The New Entry dialog stays open and shows `Error: Conflict`. The Entry is not saved. The dialog does not recover without a new save.

Temporary logging around the File System write printed nothing, so the save probably failed before it. The likely cause is the SQL transaction in `apps/logger/src/lib/store/logger.ts`. A sync commit changes the revision that the transaction reads, and [the SQL contract](../../../packages/sql/README.md#local-transaction-support) then requires a fresh transaction. Logger does not start one. Confirm this first.

## Scope

Check every Logger transaction, not only the Entry save. Retry only before the commit is issued. A failed commit keeps its unknown outcome.

## Acceptance checks

- [ ] `test:devices` passes, and CI runs it.
- [ ] A test commits to the database during a save and verifies that the save completes once.

## Comments
