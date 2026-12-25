# 06: Sync a shared vault through both paths

**What to build:** Users who share a vault can sync its encrypted history directly and through the Sync Server without switching modes. Both paths use the accepted shared vault and the same Storage Resource. See the [spec](../spec.md).

**Blocked by:** [02: Use both sync paths for one owned vault](02-dual-sync-owned-vault.md), [05: Open full-access shares in the same unlock session](05-full-access-shares.md).

**Status:** ready-for-agent

- [x] The owner shares a vault, the recipient accepts, and both Users pair their devices for that vault. The direct binding uses the shared vault's local Replica and does not replace its Storage attachment. No separate vault permission rules are added.
- [x] With Storage exchange blocked and signaling reachable, an edit reaches the other User directly. After Storage reconnects, the peer's copy delivers that edit through the original Resource to a third, server-only browser profile.
- [x] An edit from Storage reaches the same shared vault and can travel onward over the direct path. Offline edits from both Users converge without duplicate items or lost edits when the paths reconnect.
- [x] At least one such update is transferred while the receiving vault is locked and is visible after unlock. Neither transport handles the master password, a vault key, or a decrypted item.
- [x] One real-backend browser acceptance test exercises both paths and the third profile on the same shared vault. Separate direct and Storage tests do not meet this check.
