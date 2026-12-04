# 03: Refresh the vault view from durable commits

Status: ready-for-agent

Work status: open

Parent: [M2 spec](../spec.md)

**What to build:** The vault list and unlocked view show edits and incoming history once the current tab commits them. Search and filtering reuse the data held by the unlocked `VaultHandle`. The app uses `Database.onCommit` on its shared open Database instead of listening for sync change notifications.

**Blocked by:** [01: Keep an empty vault store ready to restore](01-restore-safe-vault-initialization.md). It supplies the shared Database handle and restore-safe open lifecycle.

## Acceptance checks

- [ ] In browser tests, local writes and incoming history applied in the current tab update the visible list and unlocked view without a reload. Do not promise notifications for other tabs, workers, or remote-only writes.
- [ ] Read and search reuse decrypted secrets and folders between commits. A successful write or commit invalidates stale data. Lock or handle replacement clears the cache and subscriptions, and an in-flight refresh cannot restore the decrypted view after lock.
- [ ] Remove the app's TanStack collection layer and its two dependencies. Keep CRUD and deletion coverage through the vault or app interface rather than the removed collection.
- [ ] Remove `onLocalChange` from sync and SDK attachment. Keep internal commit wakeups for sync. Update package callers, declarations, and docs; run app and affected package checks.

## Qualification limits

`Database.onCommit` already reports local durable changes in the current WASM runtime. The proposed app refresh behavior has not been tested.
