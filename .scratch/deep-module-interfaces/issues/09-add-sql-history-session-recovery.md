# 09: Add SQL restore, publication, and recovery to history sessions

**What to build:** The SQL history-session interface also covers initial restore, first upload, compare/publication, receipts, and uncertain-outcome recovery. Common callers no longer coordinate raw staging, eligibility, revision, and receipt operations.

**Blocked by:** 08 — Add checked SQL history sessions for exchange and pull.

**Status:** ready-for-agent

**Work status:** open

**Scope:** Extend the established history-session seam across the remaining common workflows, migrate Storage and browser callers, hide routine staging and receipt sequencing, and remove obsolete common workflow operations.

**Non-goals:** Do not remove advanced operations needed by a real independent caller, change staged validation policy, or add automatic replay, migration, or legacy protocol support.

**Current evidence or qualification limits:** Storage currently maps wire intents to separate eligibility, first-upload, compare, check, resolve, and receive methods. Existing initial-merge, publication-receipt, restore, and authorization tests cover these behaviors.

- [ ] Initial restore and first upload preserve pristine-destination checks and staged validation through the history-session interface.
- [ ] Compare/publication and receipt lookup or resolution preserve durable receipts and uncertain-outcome recovery.
- [ ] Stale revisions, cancellation, authorization denial, and partial committed progress retain current behavior.
- [ ] Routine staging, eligibility, revision, and receipt sequencing is absent from the common caller interface.
- [ ] Storage and affected browser callers use the new interface with no parallel legacy workflow.
- [ ] Focused SQL, browser, and real Storage WebSocket tests pass with unchanged persisted and wire formats.
