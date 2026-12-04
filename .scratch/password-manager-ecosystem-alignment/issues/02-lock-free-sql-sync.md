# 02: Run background SQL sync without Web Locks

Status: ready-for-agent

Work status: blocked

Parent: [M2 spec](../spec.md)

**What to build:** A signed-in User can upload, restore, merge, and exchange SQL history in the background even when Web Locks are unavailable. Remove `runExclusive` and the sync, app schema, and vault item locks. Keep the existing transport, session fences, revision checks, and exact publication receipts. Do not replace Web Locks with app-level locks.

**Blocked by:** None (can start immediately).

## Acceptance checks

- [ ] Real-backend Chromium, with Web Locks unavailable, can perform first upload, fresh restore, independent-history merge, and later exchange. Confirm remote data through Storage, not attachment status alone.
- [x] Concurrent attempts do not overwrite newer durable history or discard a pending publication. Recovery requires the original receipt and does not resend an unconfirmed merge. Test overlapping attempts and interrupted publication at the existing sync seam.
- [x] Sign-out and detach stop new exchange without closing the app-owned Database. Startup and exchange failures preserve the original `Error` or non-`Error` cause in sync status. Expected cancellation is not an error.
- [ ] No Web Locks remain in SQL sync source or rebuilt SQL output, or on the app's normal vault CRUD path. Ticket 06 removes the Bitwarden import lock. The separate filesystem ownership lock is out of scope.
- [x] Update sync callers, declarations, and docs. Run the focused SQL sync and dependent package checks.

## Qualification limits

Local sync tests pass. Real-backend Chromium qualification is blocked because the test backend build timed out. The shared schema/open and import lock paths remain owned by tickets 01 and 06.

## Comments

- 2026-12-04: Removed SQL sync `runExclusive` and cross-context serialization. Pending publication records now use short IndexedDB transactions with atomic operation checks; history sends retain local revision fences, and recovery checks the exact Storage receipt without resending. Removed vault-item locks. Left the schema/open and import paths untouched. Sync SDK, SDK, and password-manager package checks pass. `pnpm e2e:prepare` passed, but `cargo build --locked -p unified-server --features test-fixtures` timed out after 300 seconds at 549/561 crates, before the real-backend Chromium flow could run.
