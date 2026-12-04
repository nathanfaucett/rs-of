# 04: Attach by one database name and report errors at SDK setup

Status: ready-for-human

Work status: resolved

Parent: [M2 spec](../spec.md)

**What to build:** An app developer supplies one URI-safe name at open and attaches that same persistent Database after consent and sign-in. The SDK derives the exact Storage creation key for the verified User/Application Resource Namespace. One optional top-level `onSyncStatus` callback supplies live status, the database name, and the original cause on failure. Keep Password Manager's visible sync status and its notice policy app-owned.

**Blocked by:** [02: Run background SQL sync without Web Locks](02-lock-free-sql-sync.md) provides the real sync causes. [03: Refresh the vault view from durable commits](03-commit-driven-vault-view.md) removes the legacy attachment callback before the attachment interface changes.

## Acceptance checks

- [x] `Database.open` accepts the documented slug examples and rejects empty, whitespace-containing, escaped, and path-like input before opening IndexedDB. It does not silently rewrite names.
- [x] Attachment takes an open persistent Database plus optional history policy and validation. It rejects an in-memory Database. The app does not supply a second name, a Resource ID, or a creation key. The existing `password-manager-v1` name and lookup key stay unchanged in this ticket.
- [x] Existing pending merge candidates at internal IndexedDB keys can still be reopened for exact-receipt recovery. Regression coverage verifies the current lost-receipt candidate and legacy candidate retention.
- [x] Startup and exchange failures report through the public SDK callback. Tests preserve the original `Error` or non-`Error` cause, include the database name, and suppress late status after detach or session replacement.
- [x] READMEs, public declarations, and callers are updated. Focused SQL, sync SDK, SDK, and Password Manager checks pass. The Storage HTTP interface and SQL wire protocol do not change.

## Qualification limits

SQL name validation and current/legacy candidate recovery pass browser and sync lifecycle tests. SDK tests cover startup `Error` and non-`Error` causes, exchange status, database names, and suppression after detach or login replacement. The Password Manager check and default browser test suite pass. Real-backend Chromium did not run: the `test:backend` harness timed out after 180 seconds because `/idp/health`, `/device/health`, `/storage/health`, and `/management/health` did not become ready.

## Comments

- 2026-12-04: Implemented on `pm-attach`. `Database.open` now validates URI-safe slugs before loading SQL WASM; SDK attachment uses the caller-owned persistent Database name; and the top-level SDK status callback reports `databaseName` while preserving failure causes. App callers, public types, READMEs, and regression tests are updated. SQL check/browser test passed (1/1), sync SDK check/lifecycle tests passed (31/31), SDK check/focused tests passed (5/5), Password Manager check/browser tests passed (89 passed, 3 skipped), and targeted Biome lint plus Svelte autofixer passed. The real-backend test was attempted but did not reach the browser test because backend startup timed out. No HTTP or SQL wire changes were made.
