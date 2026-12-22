# 01: Restore a browser vault after a production restart

Status: ready-for-agent

Work status: Resolved

**Spec:** [Vault sync qualification](../spec.md) · [M2](../../../docs/goal.md#m2--single-node-encrypted-synchronization)

**Blocked by:** None (can start immediately).

**What to build:** A User creates and edits a vault offline, signs in once to set up automatic sync, and restores the vault after a cold restart of the Sync Server. A clean browser profile needs only sign-in and vault unlock, not a manual restore or sync action.

## Acceptance checks

- [x] Start a fresh production Unified Node through normal Management Create. Use no seeded Installation, account, or Resource.
- [x] In Chromium, create and edit a local vault without signing in. Sign in and verify automatic upload. Check the authorized Storage view and isolated server persistence for the absence of the test master password and plaintext item contents. Vault names are not secret under the current contract.
- [x] Stop and start the production Node with the same data root and public addresses. In a clean profile, sign in and unlock with the existing vault password. Verify the saved items and a later automatic edit exchange. Sign-out stops Storage exchange without deleting the local vault.
- [x] Configure Chromium acceptance for PRs targeting `main` and pushes to `main`, with the workspace pnpm version, a frontend build from the checkout, isolated data roots, and no registry write requirement for fork PRs.
- [ ] Verify hosted execution of this scenario on a PR and on `main`, including the fork path without registry write access.
- [x] Document one local entry point for the acceptance check, with prerequisites and what it qualifies. Reuse the existing real-backend Chromium flow; a seeded restart or an extension-only check does not count.

## Limits

No vault-format or protocol change. This qualifies the local Chromium web workflow, not Direct browser sync, native replication, or broader browser support.

## Comments

The local Chromium scenario passed. The browser acceptance CI job is configured for pull requests and `main`, without a registry image dependency. A hosted run is still pending.

The recorded local Chromium run passed. It covers fresh Create, automatic encrypted upload, the plaintext marker checks, clean-profile restore after cold restart, later edits, and sign-out. Workflow inspection confirms the PR and `main` triggers and no dependency on publishing a registry image. Hosted execution is not verified.
