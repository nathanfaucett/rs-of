# 02: Run background SQL sync without Web Locks

Status: ready-for-agent

Work status: open

Parent: [M2 spec](../spec.md)

**What to build:** A signed-in User can upload, restore, merge, and exchange SQL history in the background even when Web Locks are unavailable. Remove `runExclusive` and the sync, app schema, and vault item locks. Keep the existing transport, session fences, revision checks, and exact publication receipts. Do not replace Web Locks with app-level locks.

**Blocked by:** None (can start immediately).

## Acceptance checks

- [ ] Real-backend Chromium, with Web Locks unavailable, can perform first upload, fresh restore, independent-history merge, and later exchange. Confirm remote data through Storage, not attachment status alone.
- [ ] Concurrent attempts do not overwrite newer durable history or discard a pending publication. Recovery requires the original receipt and does not resend an unconfirmed merge. Test overlapping attempts and interrupted publication at the existing sync seam.
- [ ] Sign-out and detach stop new exchange without closing the app-owned Database. Startup and exchange failures preserve the original `Error` or non-`Error` cause in sync status. Expected cancellation is not an error.
- [ ] No Web Locks remain in SQL sync source or rebuilt SQL output, or on the app's normal vault CRUD path. Ticket 06 removes the Bitwarden import lock. The separate filesystem ownership lock is out of scope.
- [ ] Update sync callers, declarations, and docs. Run the focused SQL sync and dependent package checks.

## Qualification limits

The current implementation uses Web Locks for sync and some local operations. Atomic SQL commits alone do not protect the full publication sequence. The proposed behavior has not been tested.
