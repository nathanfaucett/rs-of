# 10: Remove duplicate commit watchers in Password Manager

**What to build:** Each open vault database in Password Manager holds one commit subscription, so every committed vault write triggers one cache invalidation and one UI refresh instead of two. See the [spec](../spec.md).

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent
**Work status:** resolved

- [ ] `Session` and `EncryptedVault` coordinate through a single `database.onCommit` subscription per open vault database rather than subscribing independently to the same vault.
- [ ] Committing an edit or receiving a sync update invalidates cached vault snapshots/items and notifies UI listeners exactly once.
- [ ] Lock, vault switch, and disposal release the single subscription cleanly without leaking listeners or missing pristine-database first restores.
- [ ] Vault unit tests assert single cache invalidation and single listener refresh per commit, and unlock/dispose cleanup.
