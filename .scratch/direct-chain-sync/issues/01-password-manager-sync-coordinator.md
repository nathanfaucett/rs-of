# 01: Extract the Password Manager synchronization coordinator

**What to build:** Give Password Manager one coordinator for its existing local and Storage synchronization lifecycle and status. Preserve the current public workflows while making the coordinator the single place that will later compose direct Chain synchronization.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

**Work status:** resolved

- [x] Existing local-only, signed-in, sign-out, and offline behavior works through the coordinator without duplicate database attachments or background workers.
- [x] The coordinator attaches the same persistent SQL Database with the existing vault history policy and validation.
- [x] Existing local, connecting, syncing, synced, and error states retain their user-visible meaning.
- [x] Detach, sign-out, vault close, and login replacement complete in a defined order without late attachment or use-after-close races.
- [x] Signed-in synchronization remains active while a vault is locked, and local vault use remains available while offline.
- [x] Current Password Manager unit and real-backend Chromium acceptance checks pass without a second synchronization workflow.
- [x] The coordinator exposes a documented composition point for direct sync without enabling that path or adding fallback behavior in this ticket.

## Evidence and limits

- Basis: `direct-chain-sync` at `c356b677`. Scope: Password Manager only; no new sync mode, fallback, data migration, or wire change.
- Red/green: the replacement test reproduced two attachments during detach; the sign-out test reproduced completion before an in-progress vault close. Both pass with the coordinator and close tracking. Focused Chromium tests also cover delayed database open, detach retry with a live SQL handle, encrypted local data retention, locked-vault sync, and offline unlock.
- Focused Chromium: 16 passed (auth/session and vault commit suites). Full Password Manager Chromium suite: 133 passed with `--maxWorkers=2`; an initial default-worker run timed out in an unchanged wrong-password test. Production build and offline Chromium acceptance: 3 passed. Package lint passed.
- Package type check is blocked by five errors in unchanged `vite.config.ts` (environment access and manifest field types) and `NewItemMenu.svelte` (possibly undefined trigger).
- Real-backend Chromium `test:sync` built `unified-server` and reached Node setup, but stopped before sign-in or encrypted exchange. The unchanged IdP `PrivateKeyKeyringRepo::load` panicked at `private_key_keyring_repo.rs:92`: unified setup uses the `Local` backend, but `load` requires `Keyring`. Stopped the run after the Node exited. Signed-in lifecycle is verified with the SDK test double only; real Storage sync is not qualified by this ticket.

### Acceptance follow-up

- The existing IdP persistence test reproduced the setup panic before the fix and passed after it. The repository now sends load, store, and delete to the selected backend. Keyring-only provider tests and focused Clippy passed. No persisted format, API, or wire change.
- The unchanged real-backend Chromium scenario passed against a fresh unified Node: encrypted upload and edit, sign-out, clean-profile restore, and offline history merge. Built the backend separately and ran the existing Playwright config directly after the wrapper timed out rebuilding. Frontend preparation regenerated the SQL WASM lockfile locally; that unrelated generated change is not committed.
- Before final integration, two workers failed the empty-store test and one worker failed the restored folder order assertion. Each run passed 132 of 133 tests. Both affected files passed in isolation (11 tests).
- The [final checks](14-chain-security-and-qualification.md#final-checks-0b0b4d7a) supersede those failures: 135 Chromium tests passed in the prepared suite, and both opt-in skips passed in a separate run. The real Storage Chromium scenario passed against a fresh unified Node. The scheduling follow-up also passed the real Storage case. The existing type-check errors are not resolved by this ticket.
