# 07: Application SDK attaches a named SQL database by Resource ID

Status: ready-for-agent

**What to build:** an application developer can attach a persistent local SQL database to a Storage Resource by its Resource ID instead of by creation key. This is what lets a member synchronize a Resource that lives in another User's namespace. The creation-key path stays unchanged for the owner's own database, and omitting the ID keeps today's behavior exactly. The sync peer resolves the supplied ID, and the existing scheduling, receipts, status reporting, and cancellation behavior are unchanged. No new test seam is added; the existing storage-sync-client and SDK vitest suites are the seam.

**Blocked by:** 04 (Sync WebSocket member sessions)

- [ ] The SDK attach option accepts a known Resource ID, and the sync peer opens the session with that store ID.
- [ ] Omitting the ID keeps the current creation-key resolution, byte for byte in behavior.
- [ ] Token-provider and authorization failures surface through the existing error path without server detail leakage.
- [ ] Sync status, receipts, wakeup scheduling, and cancellation are unchanged.
- [ ] The existing storage-sync-client and SDK vitest suites cover ID resolution, creation-key fallback, and failure reporting.
- [ ] The SDK documentation for named SQL sync states when to supply an ID.
