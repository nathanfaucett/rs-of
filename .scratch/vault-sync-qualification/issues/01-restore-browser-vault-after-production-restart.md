# 01: Restore a browser vault after a production restart

Status: ready-for-agent

**Spec:** [Vault sync qualification](../spec.md) · [M2](../../../docs/goal.md#m2--single-node-encrypted-synchronization)

**Blocked by:** None (can start immediately).

**What to build:** A User creates and edits a vault offline, signs in once to set up automatic sync, and restores the vault after a cold restart of the Sync Server. A clean browser profile needs only sign-in and vault unlock, not a manual restore or sync action.

## Acceptance checks

- [x] Start a fresh production Unified Node through normal Management Create. Use no seeded Installation, account, or Resource.
- [x] In Chromium, create and edit a local vault without signing in. Sign in and verify automatic upload. Check the authorized Storage view and isolated server persistence for the absence of the test master password and plaintext item contents. Vault names are not secret under the current contract.
- [x] Stop and start the production Node with the same data root and public addresses. In a clean profile, sign in and unlock with the existing vault password. Verify the saved items and a later automatic edit exchange. Sign-out stops Storage exchange without deleting the local vault.
- [ ] Run this scenario in CI on pull requests and the main branch. A fork PR does not need registry write access. Use one pnpm version across the workspace and CI, isolated data roots, and fresh or correctly invalidated build artifacts.
- [x] Document one local entry point for the acceptance check, with prerequisites and what it qualifies. Reuse the existing real-backend Chromium flow; a seeded restart or an extension-only check does not count.

## Limits

No vault-format or protocol change. This qualifies the local Chromium web workflow, not Direct browser sync, native replication, or broader browser support.

## Comments

The local Chromium scenario passed. The browser acceptance CI job is configured for pull requests and `main`, without a registry image dependency. A hosted run is still pending.
