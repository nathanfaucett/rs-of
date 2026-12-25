# 02: Use both sync paths for one owned vault

**What to build:** An owned vault uses direct device-to-device sync and Sync Server sync without the User switching modes or opening a second copy. Prove the behavior with the existing owned-vault workflow before extending it to shared vaults. See the [spec](../spec.md).

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

**Work status:** Resolved

- [x] Pair two devices for the same owned vault. Direct sync is available without detaching that vault from Storage. Existing device pairing remains in use.
- [x] Block Storage exchange while direct peers are reachable. An edit reaches the peer directly, then reaches the original Storage Resource after Storage reconnects.
- [x] With the direct peer unavailable, a change can still reach the same local vault through Storage. No mode switch, second local vault, or second Resource is required.
- [x] When both paths deliver overlapping history or one exchange retries, the vault converges without duplicate items or lost edits. Both paths reuse existing history validation and guarded publication.
- [x] Browser acceptance exercises both paths on the same vault. It verifies that locked devices can receive encrypted history without giving either transport a password, vault key, or decrypted item.
