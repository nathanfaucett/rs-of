# 03: Eliminate redundant SQL full-history exports on pull, reconcile, and publish

**What to build:** Offline SQL pull, browser Replica reconciliation, and guarded publication export and verify history once per step instead of repeatedly exporting, decoding, and re-importing entire databases—especially under the destination writer lock. See the [spec](../spec.md).

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent
**Work status:** resolved

- [x] SQL `serve_pull` serves directly from its single captured read-only snapshot and computed revision without importing units into a temporary in-memory database and re-discovering/re-exporting all history.
- [x] Browser `reconcile_replica` reuses already-computed revisions and exported snapshots instead of calling `history_revision()` repeatedly on unchanged handles.
- [x] Guarded publication validates the staged candidate once and avoids running two full `export_transaction_history` passes inside the live destination writer lock when comparing/publishing.
- [x] Snapshot immutability, revision mismatch rejection (`DestinationChanged`), first-upload admission (`DestinationHasHistory`), and receipt guarantees remain intact.
- [x] Operation-count tests assert bounded export and decode counts for `serve_pull`, `reconcile_replica`, and compare/first-upload publish; existing replica and lost-receipt suites pass.
