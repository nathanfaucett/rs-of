# 03: Refresh the vault view from durable commits

Status: ready-for-human

Work status: resolved

Parent: [M2 spec](../spec.md)

**What to build:** The vault list and unlocked view show edits and incoming history once the current tab commits them. Search and filtering reuse the data held by the unlocked `VaultHandle`. The app uses `Database.onCommit` on its shared open Database instead of listening for sync change notifications.

**Blocked by:** [01: Keep an empty vault store ready to restore](01-restore-safe-vault-initialization.md). It supplies the shared Database handle and restore-safe open lifecycle.

## Acceptance checks

- [x] In browser tests, local writes and incoming history applied in the current tab update the visible list and unlocked view without a reload. Do not promise notifications for other tabs, workers, or remote-only writes.
- [x] Read and search reuse decrypted secrets and folders between commits. A successful write or commit invalidates stale data. Lock or handle replacement clears the cache and subscriptions, and an in-flight refresh cannot restore the decrypted view after lock.
- [x] Remove the app's TanStack collection layer and its two dependencies. Keep CRUD and deletion coverage through the vault or app interface rather than the removed collection.
- [x] Remove `onLocalChange` from sync and SDK attachment. Keep internal commit wakeups for sync. Update package callers, declarations, and docs; run app and affected package checks.

## Qualification limits

Browser tests cover local commits and incoming SQL history applied in the current runtime. The real-Storage attachment test covers sync writes and deletes, but does not promise cross-tab, worker, or remote-only notifications. `Database.onCommit` remains scoped to the current WASM runtime.

## Comments

- 2026-12-04: Implemented and checked on `pm-view`. Added commit-driven vault refresh, handle-owned snapshot caching and cleanup, direct `VaultHandle` workflows, and removed the sync change callback and app TanStack collection. Browser, SDK, sync-SDK, and real-Storage checks passed.
