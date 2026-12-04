# 04: Attach by one database name and report errors at SDK setup

Status: ready-for-agent

Work status: open

Parent: [M2 spec](../spec.md)

**What to build:** An app developer supplies one URI-safe name at open and attaches that same persistent Database after consent and sign-in. The SDK derives the exact Storage creation key for the verified User/Application Resource Namespace. One optional top-level `onSyncStatus` callback supplies live status, the database name, and the original cause on failure. Keep Password Manager's visible sync status and its notice policy app-owned.

**Blocked by:** [02: Run background SQL sync without Web Locks](02-lock-free-sql-sync.md) provides the real sync causes. [03: Refresh the vault view from durable commits](03-commit-driven-vault-view.md) removes the legacy attachment callback before the attachment interface changes.

## Acceptance checks

- [ ] `Database.open` accepts the documented slug examples and rejects empty, whitespace-containing, escaped, and path-like input before opening IndexedDB. It does not silently rewrite names.
- [ ] Attachment takes an open persistent Database plus optional history policy and validation. It rejects an in-memory Database. The app does not supply a second name, a Resource ID, or a creation key. The existing `password-manager-v1` name and lookup key stay unchanged in this ticket.
- [ ] Existing pending merge candidates at internal IndexedDB keys can still be reopened for exact-receipt recovery. Add regression coverage before tightening app name validation.
- [ ] Test startup and exchange failures through the public SDK callback. It preserves the original `Error` or non-`Error` cause, includes the database name, and sends no late error after detach or session replacement.
- [ ] Update READMEs, declarations, and callers. Run focused SQL, sync SDK, SDK, and app checks. The Storage HTTP interface and SQL wire protocol do not change.

## Qualification limits

The SDK already derives the key from a separate name argument but replaces errors with generic messages. The new interface and legacy candidate recovery have not been tested.
