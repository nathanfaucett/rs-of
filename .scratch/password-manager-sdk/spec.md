# Password Manager: SDK-owned sign-in and named SQL sync

Status: ready-for-agent

Work status: resolved

## Problem Statement

Password Manager can use an encrypted vault offline and synchronize it after sign-in. But the app still assembles OIDC sessions, handles credentials, builds authorized Storage requests, and schedules sync. An Application developer must understand and repeat protocol and lifecycle rules to synchronize a named database. The recent switch to name-based sync also left two risks for existing Users: the remote key changed, and a pending merge from another namespace can stop sync even though the vault has no User binding.

## Solution

Make `@ofsdk/sdk` the framework-independent entry point for sign-in and named SQL sync. Password Manager supplies Application settings, a local database handle and name, and vault-specific rules. It maps SDK state to Svelte signals and owns consent, navigation, and the vault UI. The current verified session selects the remote User/Application namespace. The vault remains usable without a User account or network connection.

## User Stories

1. As an Application developer, I want to attach a local SQL database by name to the current session, so that I do not handle tokens, OAuth login identifiers, remote Resource IDs, or transport.
2. As an Application developer, I want to configure my Application, callback, and Installation, so that I do not implement Node discovery or browser OAuth defaults.
3. As an Application developer, I want token-free session and sync updates, so that I can bind them to UI signals without managing retries or cancellation.
4. As an Application developer, I want to supply my schema, validation, and merge rules, so that the SDK can reject invalid history without knowing my data format or receiving decrypted values.
5. As a User, I want to create, unlock, and edit a vault offline without an account, so that Node availability does not control access to my local data.
6. As a User, I want to sign in with the selected Installation and restore that session after reload, so that I can continue sync without signing in on every visit.
7. As an operator, I want dynamic registration and configured fixed OAuth Clients to keep working, so that deployed Applications do not require a change to their sign-in configuration.
8. As a User, I want sync to start after the first vault creation or backup restore, even when both copies were empty at sign-in, so that I do not have to trigger it manually.
9. As a User, I want sync to resume after reconnection and refresh the view when local data changes, so that I can see restored data without reloading the page.
10. As a User, I want to restore encrypted history in a fresh browser and unlock it with the existing vault password, so that Storage never needs my password or plaintext secrets.
11. As a User, I want sign-out and session replacement to stop the previous session's sync in all affected tabs, so that stale work cannot continue under a new login.
12. As a User, I want failed credential cleanup to stop sync even after reload, so that incomplete sign-out cannot silently resume uploads or require erasing my vault.
13. As a User, I want an upgrade to find the Resource created under the old remote key, so that its ID, history, and Selections remain intact.
14. As a User, I want conflicting old and new remote keys to stop automatic writes, so that an upgrade does not choose between two Resources for me.
15. As a User, I want interrupted publication to recover only against its original destination and exact receipt, so that retries do not overwrite newer local edits or use another namespace's Resource.
16. As a User, I want old vault tags and unrelated recovery records not to select or block my current destination, so that the current session and database name remain the only selectors.

## Implementation Decisions

- Share Node descriptor discovery and service URL validation behind an SDK interface. Distinguish incomplete setup from an unreachable or invalid Node. Keep deployment settings, the setup link, and user-facing messages in the app. Do not delay local vault startup for discovery.
- Extend `ApplicationSdk` with browser OAuth defaults and reuse the existing OIDC client for the protocol. Preserve configured fixed OAuth Clients and dynamic registration. The SDK owns restoration, callback verification, token renewal, cross-tab credential changes, and credential cleanup. Svelte owns route dispatch and navigation, not callback parameter parsing or session verification.
- Distinguish renewal of the same login from replacement of that login, including replacement by the same User. Invalidate old capabilities and cancel their work before waiting for cleanup. Report incomplete sign-out and prevent automatic restore after failed credential removal. Preserve the vault, and provide a retry that does not require clearing browser site data. Do not promise revocation or cancellation of writes already accepted by Storage.
- Add one public, session-scoped operation for named SQL sync. Accept the local `@ofsdk/sql` database handle, name, and validation and merge rules. Expose sync status, a notification for changes to local data, and detach. Keep verified identity, credential acquisition, remote Resource lookup, and authorized transport inside the SDK composition. Do not expose bearer tokens, OAuth login state, or remote Resource IDs through this interface. Detach stops sync without signing out or closing the app-owned database handle.
- Reuse the existing named SQL sync implementation. The sync SDK owns initial lookup, registration, upload, restore, merge, attempt serialization, retries, reconnect, and cleanup. Watch local commits before initial lookup and while both copies are empty. The app must not kick sync after mutations or own browser reconnect handlers. The app can refresh its views in response to local data changes.
- Keep the local database name `password-manager-v1`. Storage owns compatibility for the old exact remote key `password-manager-local-v1` and the canonical key `password-manager-v1`, within the authorized namespace. If only the old key resolves, reuse its Resource ID; do not copy history, change Selections, or create another Resource. Lookup and registration must agree during mixed-version use. If both keys resolve to different Resources, report a conflict before automatic writes. Do not match on display name or resurrect deleted Resources. Regenerate contracts and clients if the Storage contract changes.
- Keep publication recovery separate from local vault history. Scope recovery to the original destination and operation. Preserve existing recovery records and staged candidates during upgrade. An unrelated record must not block an otherwise valid sync or be replayed in the current namespace. Recovery that changes local history must check the local revision and exact receipt from the original destination. If either cannot be confirmed, retain the candidate and report the issue. Continue to ignore legacy User/Resource tags without rewriting them or using them as authorization.
- Move generic SQL schema comparison behind `@ofsdk/sql`. The app declares its schema and validates encrypted vault envelopes and records; it does not query and normalize the engine catalogs. Keep the vault format, encryption, lock/unlock, backup, import, offline asset caching, and local view adapters in the app.
- Land the SDK and compatibility support before switching the app. Delete the custom OIDC factory, Node discovery implementation, session and sync controllers, route-level sync scheduling, direct Storage source import and alias, obsolete alias tests, and unused low-level dependencies at cutover. Move seeded OAuth Client settings into test launchers. Build from public workspace exports in dependency order. Update current docs and remove obsolete guidance. Do not leave a second app-specific path.

## Testing Decisions

- **Primary seam: the existing real-backend Password Manager browser flow.** Reuse the Installation and seeded fixtures. Verify offline startup, create and unlock, dynamic and fixed-client sign-in, first commit after an empty start, backup restore, reload, reconnect, and restore in a fresh browser. Verify that views update and Storage receives ciphertext. Check cross-tab sign-out and replacement while sync is in progress. Neither path may erase the vault.
- **Shared SDK seam: public session and named SQL sync interfaces.** Reuse existing OIDC and SQL lifecycle tests for same-login renewal, same-User replacement, failed credential cleanup followed by reload, and cancellation during token acquisition, startup, or upload. Exercise lost receipts, failed local publication, revision changes, retired sessions, unrelated recovery records, and legacy tags. Test observable outcomes: whether a write is sent, which namespace is used, and which data survives. Replace tests for deleted app controllers rather than mirroring them.
- **Storage owner seam: the named Resource contract.** Check old-key-only reuse with the original ID and Selections, canonical-only use, no matching Resource, deleted or initializing entries, namespace isolation, mixed-version concurrent registration, and two live keys resolving to different Resources. Verify that lookup does not create data and that conflicts produce no automatic writes.
- Check that the SQL facade accepts equivalent schema definitions and rejects incompatible ones. Run focused builds, tests, type checks, and lint for affected packages; then run the real-backend browser checks. Run the applicable Storage Rust and generated-contract checks if that owner changes.

## Out of Scope

- New vault features, a vault format rewrite, changing the local database name, or deleting browser data.
- New identity providers, new OAuth flows, Management Application migration, Device approval or Selection changes, and changes to the Storage inventory UI.
- A generic sync layer for KV, filesystems, or native replication. Automatic reconciliation of two distinct remote Resources is also out of scope.

## Further Notes

- Advances [M2: Single-Node encrypted synchronization](../../docs/goal.md#m2--single-node-encrypted-synchronization).
- Completion requires Password Manager to use the public SDK with no app code that reads credentials, assembles sync identity, looks up remote Resources, or schedules remote sync. New and existing vaults use the same named attachment interface.
- Current evidence is from source review: named upload, restore, and merge already exist, but Password Manager does not use `ApplicationSdk`. The old remote key is confirmed in source history; its presence in any running Installation was not checked. This specification does not qualify the proposed behavior.

## Comments

Ticket 02 supersedes the old-key compatibility sections above. Only `password-manager-v1` is used; no migration or fallback. See the tickets for validation limits.
