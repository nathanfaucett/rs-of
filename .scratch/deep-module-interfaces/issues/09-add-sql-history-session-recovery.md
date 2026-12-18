# 09: Add SQL restore, publication, and recovery to history sessions

**What to build:** The SQL history-session interface also covers initial restore, first upload, compare/publication, receipts, and uncertain-outcome recovery. Common callers no longer coordinate raw staging, eligibility, revision, and receipt operations.

**Blocked by:** 08 — Add checked SQL history sessions for exchange and pull.

**Status:** ready-for-agent

**Work status:** resolved

**Scope:** Extend the established history-session seam across the remaining common workflows, migrate Storage and browser callers, hide routine staging and receipt sequencing, and remove obsolete common workflow operations.

**Non-goals:** Do not remove advanced operations needed by a real independent caller, change staged validation policy, or add automatic replay, migration, or legacy protocol support.

**Current evidence or qualification limits:** Storage currently maps wire intents to separate eligibility, first-upload, compare, check, resolve, and receive methods. Existing initial-merge, publication-receipt, restore, and authorization tests cover these behaviors.

- [x] Initial restore and first upload preserve pristine-destination checks and staged validation through the history-session interface.
- [x] Compare/publication and receipt lookup or resolution preserve durable receipts and uncertain-outcome recovery.
- [x] Stale revisions, cancellation, authorization denial, and partial committed progress retain current behavior.
- [x] Routine staging, eligibility, revision, and receipt sequencing is absent from the common caller interface.
- [x] Storage and affected browser callers use the new interface with no parallel legacy workflow.
- [x] Focused SQL, browser, and real Storage WebSocket tests pass with unchanged persisted and wire formats.

## Comments

`Database::history_session` now covers `restore`, `admit_first_upload`, `receive_publication`, `publication_receipt`, and `resolve_publication`. The old separate eligibility, first-upload, compare, check, resolve, and receive operations are deleted without aliases. Browser reconciliation and direct-replica publication moved into `ofdb-sql` behind the peer and validation ports, and the WASM facade exposes `serve_replica_snapshot` and `receive_replica` instead of raw staging, revision, and fence helpers. Storage maps its wire intents to the smaller session interface and keeps its own authorization checks. Persisted stores, SQL v7, receipt records, and the browser journal encoding are unchanged. Focused SQL, Storage WebSocket, and Chromium browser tests pass; WAN, multi-Device, and native runtime behavior are not requalified by this change.
