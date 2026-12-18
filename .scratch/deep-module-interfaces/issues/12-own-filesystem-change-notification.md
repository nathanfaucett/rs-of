# 12: Make filesystem attachment own local change notification

**What to build:** Browser filesystem attachments synchronize after ordinary local writes without application-managed wake calls. High-level Storage and direct-peer attachment share SQL's attach/detach model, and Logger no longer forwards SQL commits to filesystem sync.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

**Work status:** open

**Scope:** Expose browser metadata-change notification, subscribe inside high-level filesystem attachment, remove manual wake wiring from affected applications, and preserve initial exchange, browser wakeups, detach, and local-data retention.

**Non-goals:** Do not add durable replay, remote deletion, new Residency behavior, new direct-peer approval rules, or a new filesystem synchronization protocol.

**Current evidence or qualification limits:** Native filesystem already exposes coalesced metadata notification, while the browser wrapper does not. Logger currently wakes filesystem sync from SQL commit subscriptions. Browser and real-backend filesystem qualification remains limited to existing scenarios.

- [ ] Browser metadata notification is coalesced, is not durable replay, and requires reconciliation after lag.
- [ ] High-level filesystem attachment performs its initial exchange and subscribes to local changes internally.
- [ ] A local filesystem write triggers Storage and affected direct-peer synchronization without a caller-supplied manual wake.
- [ ] Logger's SQL-to-filesystem wake forwarding is removed while attachment records and content still converge in supported scenarios.
- [ ] Detach unsubscribes, rejects new work, waits for admitted work, and preserves local content on cancellation, failure, and sign-out.
- [ ] Focused filesystem, SDK browser, Logger, and real-backend synchronization tests pass after dependency rebuilds.
