# 04 — Logger cannot save an Entry with an image during direct sync

Status: needs-triage
Work status: resolved

Found during [verified documentation](../../documentation/spec.md).

**User outcome** — A User can save an Entry while direct sync runs.

## Cause

Three faults combined. A sync commit replaces the snapshot that an open SQL transaction reads, and the transaction then fails with a conflict. That is correct behavior.

1. Logger wrote the image file inside the SQL transaction, so the transaction stayed open for a long time.
2. No caller started a fresh transaction. The SQL package reported a conflict as a general `storage` error, so callers could not detect it.
3. The engine read row history through an adapter that changed errors to text and back. A conflict there lost its type, so the existing restart of plain reads did not work either.

## Resolution

- A conflict has its own error kind in Rust, the wire protocol and `@ofsdk/sql`, and keeps it through every storage adapter. It proves that nothing was applied, also when it occurs at the commit.
- Single statements start again after a conflict, for writes as well as reads.
- `Client.withTransaction` starts an action again in a fresh transaction, at most 16 times. All six Logger transactions use it.
- Logger writes image files before it opens the transaction, and checks the image identity again inside it.
- A lost commit result keeps its unknown outcome and its recovery.

## Acceptance checks

- [x] `test:devices` passes, and CI runs it in the `logger-sync` job.
- [x] A test commits to the database during a save and verifies that the save completes once.

## Comments

- The Password Manager also uses explicit transactions. They are short and hold no slow work, but they do not start again after a conflict. The User sees the error and must save again.
