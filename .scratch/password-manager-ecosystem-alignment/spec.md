# Password Manager Ecosystem Alignment

Status: ready-for-agent

Work status: resolved

Milestone: [M2 — Single-Node encrypted synchronization](../../docs/goal.md#m2--single-node-encrypted-synchronization)

## Problem Statement

Password Manager already works offline and synchronizes encrypted SQL history after sign-in. Its browser sync depends on Web Locks, its attachment caller supplies a name it already used to open the database, and startup hides useful sync errors. Listing an empty vault store can write schema history before first restore. The unlocked view has a second data store, local-only users can miss notices, and vault names are stored in plaintext.

## Solution

Open a local SQL database with one URI-safe name. After consent and sign-in, attach the same open Database and let the SDK synchronize in the background without Web Locks. Set up error handling once. Refresh the unlocked view from durable commits in the current tab. Keep encrypted vault CRUD, lock/unlock, offline restart, and encrypted-file recovery; remove product features that do not serve the reference workflow.

## User Stories

1. As an app developer, I want to name a database once, so that I do not manage a Resource ID or Storage creation key.
2. As an app developer, I want invalid names rejected at open, so that input cannot create an unintended local store or remote key.
3. As a local-only vault user, I want to create, read, edit, and delete encrypted records, so that I can work without sign-in or a network.
4. As a local-only vault user, I want to reopen the app offline, so that I can unlock the same vault after restart.
5. As a vault user, I want to list vaults in a fresh browser before signing in, so that viewing an empty list does not block remote restore.
6. As a signed-in User, I want the first local vault to upload in the background, so that I do not need to run a separate sync action.
7. As a signed-in User, I want to unlock a restored vault with its existing password, so that OIDC sign-in does not replace vault encryption.
8. As a signed-in User, I want independent local and remote histories to merge safely, so that a conflict or interrupted exchange does not silently overwrite data.
9. As a vault user, I want the current tab to reflect committed edits and incoming history, so that I can see the latest data applied in that tab.
10. As a vault user, I want search and filtering to reuse unlocked data, so that browsing does not decrypt every row again.
11. As a vault user, I want the app to discard decrypted views on lock, so that they do not remain available after the session ends.
12. As an app developer, I want one SDK callback with the actual sync error and database name, so that I can diagnose a failure without configuring each attachment.
13. As a User, I want sign-out to stop exchange without closing or deleting local data, so that I can continue to use the local vault.
14. As a vault user, I want Storage to hold encrypted names and records, so that it cannot read my vault names or secret values.
15. As a vault user without an account, I want to see offline readiness failures and real reconnect notices, so that I know when offline use is available.
16. As a vault user, I want encrypted-file recovery without Storage, so that I can restore a supported backup in clean browser storage.
17. As a developer with `password-manager-v1` data, I want a clear upgrade path, so that a new empty store does not look like data loss.
18. As a reference-app maintainer, I want shared headless helpers but app-owned UI and vault rules, so that other apps can reuse browser behavior without taking on Password Manager dependencies.

## Implementation Decisions

- **Database name and attachment.** `@ofsdk/sql` rejects an empty name or one outside a strict ASCII URI-safe slug at `Database.open`, before opening IndexedDB. Accept names such as `main-db`, `core`, and `password-manager-v2`; reject whitespace, separators, and escaped input without rewriting it. Treat the name as the app's unique local store key, not as a globally unique Resource ID. `ApplicationSdk.attachSqlDatabase` accepts the caller-owned open persistent Database plus optional `records` and `validate`. Read its name from `Database.storageName`; do not take a second name. The SDK derives the exact Storage creation key from that name within the verified User/Application Resource Namespace. Reject in-memory databases. Lower-level Storage and administrative contracts keep their existing Resource IDs.
- **Schema initialization.** Put the restore-safe schema initialization mechanism in `@ofsdk/sql`; the app supplies its schema. Opening or listing an empty store must not write retained SQL schema history. Initialize schema when the first local write needs it, through an atomic transaction. Use existing validation for a populated store. A concurrent local commit can invalidate a restore; keep the local data and use the guarded sync path. The app does not call `initialRestoreIsEligible()`.
- **Background SQL sync.** Remove Web Locks and `runExclusive` from first upload, restore, merge, and established exchange. Remove the app's schema, item, and import locks; do not replace them with app-level locks. Keep the existing background transport, lifecycle coalescing, session and revision checks, private staging, and exact publication receipts. Atomic SQL commits alone do not protect a multi-step publication. Concurrent attempts must not bypass those checks, clobber pending recovery, resend an unconfirmed merge, or overwrite newer committed data. Keep detach and sign-out scoped to the current login; they must not close the caller's Database.
- **SDK status and errors.** Use one optional top-level `onSyncStatus` callback in `SdkOptions` and `BrowserApplicationSdkOptions` (the status-bearing equivalent of `onSyncError`). It receives the status, the actual `Error` on failure, and `databaseName` as context. Preserve the original `Error`, or retain a non-`Error` thrown value as its cause. Forward startup and exchange failures through the same callback; do not report expected cancellation as failure or report after detach or session replacement. Keep the app's status display and notification policy in its SDK glue. Do not add an error callback to each attachment.
- **Commit-driven view.** Remove `onLocalChange` from sync and attachment options. The app subscribes to `Database.onCommit` on its open Database for the vault list and unlocked view. Remove `@tanstack/db`, `@tanstack/svelte-db`, and the app's collection layer. Read reactive app state from the unlocked `VaultHandle`; cache decrypted secrets and folders in that handle. Invalidate after successful local writes or commits, reuse data for reads and search between commits, and release the cache and subscriptions on lock or handle replacement. Do not let a refresh started before lock publish decrypted state afterward. `Database.onCommit` covers durable writes and incoming history applied in the current WASM runtime. IndexedDB owns cross-context persistence; the hook does not promise notifications from other tabs, workers, or remote-only writes.
- **Headless browser helpers.** Move service-worker registration and offline readiness state into `@ofsdk/svelte-headless`. Reuse its `isOnline()` state. Extract generic idle timing only if it needs no vault or SDK dependency; keep the decision to lock and all crypto in the app. Keep the service worker's cache policy, SDK glue, notifications, dialogs, other UI, and CSS tokens app-owned. Render the notification host for all users. Show “Back online” only on an offline-to-online transition, not at startup.
- **Vault format.** Use one app-owned schema definition for SQL DDL, history record rules, row parsing, and database validation. Store the vault name in the authenticated encrypted envelope, not a readable SQL column or Storage catalog label. Before unlock, identify vaults with a non-secret label; show the decrypted name after unlock. Keep staged history validation and malformed-record rejection. Do not pass the master password or decrypted records to the SDK.
- **Reference scope.** Remove the generator and dictionary, Bitwarden JSON import and export, TOTP, and `card`, `identity`, and `sshKey` item kinds. Keep core encrypted secret and folder CRUD and the current encrypted-file backup/recovery flow as the offline recovery deliverable. Remove obsolete UI, dependencies, docs, fixtures, checks, and the empty architecture directory. Replace standalone checks for retained offline behavior with browser assertions; remove JSON-export checks with the feature. Enable, replace, or delete each of the four skipped backup, folder, and authentication tests. Keep coverage for retained behavior, including failed vault creation and invalid backup rejection.
- **Compatibility.** Ship the vault format under `password-manager-v2` for both IndexedDB and named Storage lookup. Do not silently read, overwrite, delete, or migrate `password-manager-v1` data or Resources. Document that v2 starts empty, how to reopen v1 data with the prior app, and how to reset development fixtures explicitly. Keep encrypted-file recovery for current-format backups and reject unsupported older schema payloads with clear guidance. Apply the public name rule to app databases, not to reopening previously retained merge candidates at their internal IndexedDB keys: keep a recovery path and test it before changing the name rule. Update package READMEs, declarations, workspace callers, and fixtures for the API breaks. No Storage HTTP or SQL wire change is intended.

## Testing Decisions

Use existing public seams. Assert committed data, visible UI, and reported errors, not private method calls or internal scheduling order.

- **Primary seam: Password Manager in Chromium with the real Sync Server.** Extend the existing sign-in, fresh-browser restore, and real-Storage ciphertext tests. Start with Web Locks unavailable. Visit the empty vault list before signing in. Cover first upload, later edits and deletes, fresh-browser restore and unlock, independent-history merge, current-tab refresh after local and incoming commits, and sign-out. Read remote rows through the Storage contract and check that vault names, secret values, and the master password are absent from readable payloads. A successful attach does not prove publication.
- **Local browser seam: Password Manager without an account.** Extend the existing vault browser tests for CRUD, search after edits, reload and unlock offline, lock during refresh, current-format encrypted-file restore, and first-load versus reconnect notices. Prove offline readiness with the production build and a browser that has first installed the service worker; a check of build output alone is insufficient.
- **Focused seams: `Database`, SQL sync lifecycle, and `ApplicationSdk`.** Extend existing SQL browser commit and history tests, sync lifecycle tests, and SDK attachment tests. Cover name rejection before opening, empty reads followed by restore, simultaneous initialization or local-write/restore attempts, concurrent publication and receipt recovery (including pre-change candidate names), and error identity plus `databaseName` for both startup and exchange failures. Cover cancellation, detach without closing the Database, and failure without partial or stale publication. Use the headless helper's public state for focused readiness or timer tests only where the browser tests do not isolate the failure.

### Acceptance checks

- Run `build`, `check`, `test`, and `lint` with `pnpm --filter` for `@ofsdk/sql`, `@ofsdk/sync-sdk`, `@ofsdk/sdk`, and `@ofsdk/svelte-headless`, then check affected dependents.
- For `@ofsdk/password-manager`, run `check`, `test`, `test:offline`, `test:backend`, and `test:e2e`. Keep `test:offline` as the entry point when replacing its standalone scripts. Run the real Create scenario for independent-history merge and interrupted publication if those cases remain in that scenario.
- Run `pnpm check` and `pnpm lint` at the workspace root.
- Scan all tracked `packages/` and `apps/password-manager/` for Web Locks, including multiline calls and tracked SQL build output. Require zero calls in SQL sync and Password Manager. The separate generated filesystem example has an existing OPFS ownership lock; report it explicitly rather than counting it as SQL sync or changing filesystem ownership in this work.

## Out of Scope

- Cross-tab change propagation, `BroadcastChannel`, durable remote replay, or changes to `db/btree-indexeddb` to deliver notifications between tabs.
- Native Device approval, Selection, multi-Device placement or convergence, and filesystem ownership locks.
- Shared UI, CSS tokens, vault crypto, or framework-specific SDK glue in `@ofsdk/svelte-headless`.
- Production password-manager features, automatic migration of retired vault data, or a new Storage authority, route, or wire protocol.

## Further Notes

- **Dependencies:** Land SQL name validation and restore-safe initialization before the SDK and app attachment change. Land lock removal and cause propagation in `@ofsdk/sync-sdk` before wiring the top-level SDK callback. Land the headless helper before removing the app wrapper. Ship the vault version change with its schema, validators, fixtures, and recovery docs.
- **Current evidence:** The existing SQL hook is runtime-local. The SDK already derives the creation key from its separate `name` argument, but it replaces errors with generic messages. Merge recovery currently opens a generated internal name that would fail a strict app slug check. These are source observations, not validation of the proposed behavior.
- **Qualification limit:** The post-review integration passed the full real-backend Chromium Create/Join suite, including lock-free vault sync, Storage ciphertext inspection, fresh-browser restore, and independent-history merge. Cross-browser support remains unqualified. Workspace lint still reports five existing formatting issues; no broad rewrite was made.

## Comments

- 2026-12-04: Published the ecosystem alignment plan as a ready-for-agent specification.
- 2026-12-04: Implemented tickets 01–07 on integration branch `password-manager-ecosystem-alignment`. Package build, check, test, and lint passed for `@ofsdk/sql`, `@ofsdk/sync-sdk`, `@ofsdk/sdk`, and `@ofsdk/svelte-headless`. Password Manager check, tests, offline tests, backend tests, and app Playwright tests passed. `pnpm check` passed. `pnpm lint` still fails on formatting in `e2e/create-installation.e2e.ts`, `e2e/password-manager-editing.e2e.ts`, `e2e/playwright.config.ts`, `e2e/storage-inventory.e2e.ts`, and `packages/storage-client/src/index.ts`; the last three files are unchanged by this work, and no broad formatting rewrite was made. The real Create test passed 1/1 on commit `e784b75d`; four later attempts, including one on `5cfc4b84`, stopped before sync at the Portless Node setup request; see ticket 02 for details.
- 2026-12-04 (post-review): Merged review-fix commit `88c36662` as `b89b33a9`. It adds atomic backup restore, a strict public SQL name check with an internal candidate recovery path, decrypted-cache reuse, latest-result selector guards, and explicit v2 reset safety. SQL browser tests passed (77), sync SDK tests passed (50), Password Manager tests passed (97), and root `pnpm check` passed. Targeted Biome checks passed for changed code. The exact Create rerun on `b89b33a9` timed out at `/setup/node` before synchronization. Root `pnpm lint` still reports five existing formatting failures.
- 2026-12-05: Traced the Create timeout to the developer `.env`: Password Manager contacted the developer IdP instead of the test Node. Isolated frontend environment files and corrected the Join fixture file assertion. The exact Create scenario passed, and the full real-backend Chromium Create/Join suite passed (3/3).
