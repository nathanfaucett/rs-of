# 07: Application SDK attaches a named SQL database by Resource ID

Status: ready-for-agent
Work status: resolved

**What to build:** an application developer can attach a persistent local SQL database to a Storage Resource by its Resource ID instead of by creation key. This is what lets a member synchronize a Resource that lives in another User's namespace. The creation-key path stays unchanged for the owner's own database, and omitting the ID keeps today's behavior exactly. The sync peer resolves the supplied ID, and the existing scheduling, receipts, status reporting, and cancellation behavior are unchanged. No new test seam is added; the existing storage-sync-client and SDK vitest suites are the seam.

**Blocked by:** 04 (Sync WebSocket member sessions)

- [x] The SDK attach option accepts a known Resource ID, and the sync peer opens the session with that store ID.
- [x] Omitting the ID keeps the current creation-key resolution, byte for byte in behavior.
- [x] Token-provider and authorization failures surface through the existing error path without server detail leakage.
- [x] Sync status, receipts, wakeup scheduling, and cancellation are unchanged.
- [x] The existing storage-sync-client and SDK vitest suites cover ID resolution, creation-key fallback, and failure reporting.
- [x] The SDK documentation for named SQL sync states when to supply an ID.

## Closeout

SDK and sync-client tests cover Resource ID attach, creation-key fallback, and sanitized failures. Scheduling, receipts, and cancellation use the existing path. SDK build, type check, and lint passed. Latest Chromium SDK run: 29 passed after earlier flakiness; not a shared-workflow browser run.
