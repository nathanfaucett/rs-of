# 08: Add checked SQL history sessions for exchange and pull

**What to build:** SQL callers use one history-session interface for ordinary checked exchange and revisioned pull. Storage maps its existing exchange and pull intents to that interface while retaining caller-owned authorization.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

**Work status:** open

**Scope:** Add the goal-oriented history-session seam, implement ordinary exchange and revisioned pull for supported backends, migrate Storage and other callers, and remove the superseded common operations for these workflows.

**Non-goals:** Do not implement initial restore or publication recovery in this ticket, move Installation authorization into `ofdb`, or change SQL history protocol version 7.

**Current evidence or qualification limits:** The current Database interface exposes separate exchange and serving operations with caller-managed configuration and checks. Existing SQL exchange and Storage WebSocket tests provide prior art.

- [ ] One public history-session operation covers checked ordinary exchange without raw staging setup.
- [ ] Revisioned pull preserves read-only delivery and exact revision behavior through the same session abstraction.
- [ ] Transport and authorization or cancellation checks remain caller-provided.
- [ ] Storage exchange and pull callers use the new interface, and old common operations for those workflows are removed.
- [ ] Focused SQL and Storage sync tests pass, including revocation during an admitted session and valid earlier committed progress.
- [ ] SQL history wire payloads and persisted formats remain unchanged.
