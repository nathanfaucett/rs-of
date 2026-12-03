# Automatic Password Manager synchronization

Status: ready-for-agent

Work status: resolved

Milestone: M2 — Single-Node encrypted synchronization; supports M3 — Two-Device offline use and administration.

## Problem Statement

Password Manager exposes synchronization as a second manual workflow inside the vault selector. A signed-in User must connect a local database, find a remote database, review destinations, approve uploads or merges, attach sync, detach sync, and request synchronization. These commands obscure the primary task of selecting and using a vault.

The current first-upload path can stop with a Device Selection authorization error. The browser tests then grant permissions and set Selection through administrative APIs before they can continue. A test that stops at this error, or that only exercises an SDK call without completing remote exchange, does not qualify Password Manager synchronization.

The unlocked-vault page also renders Sync Status beside the filters instead of inside the main navigation sidebar. Its text directs the User back to the manual selector workflow.

Password Manager should not know about Devices, Device Selection, Resource IDs, or replica placement. It should use its verified User/Application session and the Storage synchronization transport. Management, Device, and Storage own setup and placement.

## Solution

Synchronization becomes an automatic background property of a signed-in Password Manager session.

The vault selector focuses on vault selection and creation. Signing in is the only synchronization-related User action. After sign-in or session restoration, Password Manager automatically establishes the correct remote relationship, restores or merges data when required, activates bidirectional exchange, and synchronizes later local changes. Reconnect and page resume triggers retry failed or interrupted work without manual commands.

The main navigation sidebar contains a compact live synchronization status. It reports local-only, connecting, syncing, synced, and error states. It contains no connection, attachment, detachment, or manual-sync controls. The unlocked-vault content area contains only vault functionality.

Storage authorizes browser WebSocket exchange using the current User/Application Storage capability, Resource namespace, requested actions, token validity, and expiration. Browser synchronization does not query Device Selection and does not require Password Manager to call Management or Device APIs. Management, Device, and Storage retain ownership of Device approval and placement outside the application.

## User Stories

1. As a vault User, I want the selector to show my vaults and creation action without synchronization commands, so that I can immediately choose what to unlock.
2. As a local-only User, I want to create and use encrypted vaults without signing in, so that network setup never blocks local access.
3. As a signed-out User, I want one clear sign-in action, so that I can enable synchronization without learning database connection terminology.
4. As a signed-in User with an established binding, I want synchronization to activate automatically, so that I never need to reattach it.
5. As a signed-in User with local vaults and no remote Resource, I want the application to upload them automatically, so that the server becomes a replica without a separate connection workflow.
6. As a signed-in User on a fresh browser with a remote vault, I want the application to restore it automatically, so that I can unlock it with its existing password without finding a Resource myself.
7. As a signed-in User with independent local and remote histories, I want them reconciled automatically through the guarded merge operation, so that no vaults or deletion history are discarded.
8. As a User whose first upload was interrupted, I want exact publication and local-binding recovery to resume automatically, so that I do not need to diagnose receipts or pending saves.
9. As a User whose merge was interrupted, I want the exact pending operation to resume or resolve safely, so that an uncertain publication does not cause an unguarded retry.
10. As a User editing an unlocked vault, I want each local commit to trigger background push/pull exchange, so that my changes reach Storage without a Sync now button.
11. As a User returning online, I want synchronization to retry automatically, so that offline changes converge after reconnection.
12. As a User returning to a backgrounded or restored page, I want synchronization to resume automatically, so that a suspended tab does not remain detached.
13. As a User whose access token was renewed, I want the transport to reauthorize and resume automatically, so that token maintenance does not become a vault task.
14. As a User with a transient transport failure, I want a concise error status and automatic retry on the next lifecycle trigger, so that my local changes remain available and no manual repair screen appears.
15. As a User signed in to the wrong account or Installation, I want synchronization to stop without replacing the binding or local data, so that one account cannot overwrite another account's vaults.
16. As a User reading the navigation sidebar, I want to see whether vaults are local-only, connecting, syncing, synced, or blocked by an error, so that synchronization is visible without opening another page.
17. As a User with collapsed navigation, I want an accessible abbreviated sync status, so that the state remains available without widening the sidebar.
18. As a mobile User, I want the same sync status inside the navigation drawer, so that narrow layouts do not move status into vault content.
19. As a User reviewing vault items and filters, I want no Sync Status card above the filters, so that the content area stays focused on vault work.
20. As a User signing out, I want active exchange canceled and unlocked vaults locked, so that later transport work cannot use the ended session.
21. As a User restoring an encrypted backup file, I want that explicit file operation to remain available and to trigger automatic synchronization afterward, so that backup recovery does not require a second connection step.
22. As a security-conscious User, I want Storage to receive only encrypted vault history, so that synchronization never exposes master passwords or plaintext secret records.
23. As an Installation operator, I want Password Manager to remain unaware of Device and Management APIs, so that application sign-in does not bypass service ownership or require administrative credentials.
24. As a maintainer, I want browser synchronization and native Device replication to have distinct authorization rules, so that removing the browser Selection gate does not weaken native replica placement.
25. As a maintainer, I want real-browser tests to prove remote writes and later pull/push updates, so that the suite cannot pass after only a catalog lookup, Resource registration, attach, or authorization failure.
26. As a maintainer, I want obsolete manual-workflow tests and guidance removed, so that tests and documentation describe only the current automatic behavior.
27. As a maintainer, I want no legacy binding reader, compatibility branch, new metadata version, or migration, so that the implementation has one current synchronization contract.

## Implementation Decisions

- Password Manager owns vault encryption, local vault use, sign-in consent, and invocation of the public synchronization SDK. It does not own transport authorization, Device setup, Resource placement, Management permissions, or remote reconciliation internals.
- Remove manual Connect local database, Find remote database, Confirm and upload, Restore database, Approve and merge, Reattach sync, Detach sync, Sync now, Retry first upload, Retry local save, Retry pending merge, and pending-merge archive controls from the User interface.
- Keep sign-in, sign-out, vault creation, vault unlocking, and encrypted-file backup restoration as explicit User actions. They are identity or file operations, not synchronization commands.
- Move synchronization orchestration behind the existing application synchronization-state boundary. The selector and sidebar observe state; they do not implement remote exchange.
- On verified sign-in or restored session, inspect the current binding and remote state, complete the required initial operation, and activate the established bidirectional session.
- A matching established binding activates exchange immediately. A binding for another account or Installation remains untouched and produces an error status.
- With no binding, a populated local database and no remote Resource use guarded first upload. A pristine local database with a remote Resource uses read-only restore. Independent local and remote histories use exact-snapshot merge.
- Initial upload retains the current destination-history checks and publication receipt. Restore retains pristine-local checks and encrypted-history validation. Merge retains exact local/remote revisions, candidate validation, compare-publish, and local-publication checks. Automation removes review clicks, not safety checks.
- Pending upload or merge recovery runs only with the exact retained operation and verified session required by the SDK. An operation owned by another session fails closed and leaves local vault use available.
- Successful restore or merge refreshes the vault selector before the User chooses a vault. Successful initial establishment then activates normal commit-driven exchange.
- Established exchange runs on activation, local commits, browser reconnect, page show, focus, and session renewal. Lifecycle triggers share one in-flight operation and cannot start competing upload, restore, merge, or attachment sessions.
- Empty local state with no remote Resource remains idle until vault creation or backup restoration. Those local operations trigger the same automatic orchestration.
- Signing out and session replacement cancel active work before credentials change. Page teardown closes transport. A later page resume starts it again from the verified session.
- Sync Status is part of main navigation, including desktop collapsed mode and the mobile drawer. It uses the live orchestration and transport state rather than instructions to lock the vault.
- Error text reports the failed operation and retained local-data guarantee. It does not instruct the User to configure Selection, Resource IDs, Management roles, or Device permissions.
- The application session requires no Device URL or Device identity. The browser synchronization client continues to use verified IdP, Storage, Application, and User context only.
- Storage WebSocket authorization uses the same User/Application token boundary as other browser Storage operations. It checks the storage:sync capability, read/write actions required by the direction, exact User/Application Resource namespace, token validity, and expiration at admission and later exchange or publication checks.
- Browser WebSocket authorization does not call selected-resources or Selection-snapshot APIs and does not check admin_allowed, pending_cleanup, serving-Device ownership, or per-Resource Selection.
- Native Device-to-Device replication continues to enforce Device approval, Selection, deselection, revocation, and placement through its owning services. The browser change does not alter those native rules.
- Management, Device, and Storage setup determine where the serving replica lives. No setup data or administrative token is exposed to Password Manager for this purpose.
- Replace the current contract directly. Do not preserve the manual workflow, read obsolete binding formats, add a format version, migrate persisted metadata, or retain parallel legacy guidance. Invalid current metadata fails closed without making local vaults unreadable.
- Update current application and Storage documentation to describe automatic User/Application synchronization and native-only Selection. Remove claims that browser sync requires explicit activation or Selection.

## Testing Decisions

- Use the existing real-backend Playwright Password Manager workflow as the primary seam. Drive sign-in and vault operations through the browser UI. Do not click synchronization commands because those commands will no longer exist.
- Verify first upload through the public Storage API after ordinary UI sign-in and vault creation. Assert that remote history contains the expected encrypted records and contains neither plaintext secrets nor the master password.
- Prove that the test reached exchange rather than setup: require the remote ciphertext query to succeed, require later local edits to change remote ciphertext, and require a second browser to restore and display the same vault records.
- For an established binding, edit offline, reconnect through the browser lifecycle, and verify remote convergence. Change remote state through the supported second-browser workflow and verify that the first browser pulls it without a manual-sync action.
- Exercise fresh-browser restore and independent-history merge through sign-in alone. Verify all vault identities, retained deletions, and encrypted records through public behavior.
- Retain interrupted-publication scenarios, but trigger recovery through reload, page resume, focus, or reconnect. Verify exact operation behavior and remote/local results rather than the presence of retry buttons.
- Assert that the selector has no manual synchronization controls and that live sync status is inside desktop and mobile navigation, not beside vault filters.
- Assert that sign-out cancels transport and that a different account cannot replace an existing binding or local vaults.
- Keep focused Storage WebSocket tests at the service authorization seam. Verify User/Application namespace, read/write action, expiration, and recheck failures. Remove tests that require Selection for browser upload, restore, merge, or exchange.
- Keep native replication tests that prove Selection, deselection, revocation, and placement. Do not rewrite them to use browser authorization rules.
- Use existing SDK tests for guarded upload, restore, merge, and publication invariants where UI coverage cannot safely induce a race. These tests supplement rather than replace real-browser exchange evidence.
- Run focused application and Storage tests during implementation, then affected TypeScript and Rust checks. Run the real-backend Chromium scenario before claiming browser synchronization qualification; unit tests alone are insufficient.

## Out of Scope

- Continuous remote delivery or durable replay beyond the existing commit, lifecycle, and reconnect triggers.
- New transport protocols, multihop forwarding, or changes to SQL history framing.
- Password Manager knowledge of Device approval, Device pairing, Selection, Resource IDs, Management roles, or replica placement.
- Removing Selection or Device authorization from native Device-to-Device replication.
- Automatic sign-out or automatic encrypted-file backup selection. These remain deliberate User actions.
- Production password-manager qualification, new vault item types, import formats, or unrelated UI redesign.
- Backward compatibility, legacy binding readers, metadata versions, migrations, or preservation of the manual synchronization workflow.
- Qualification of additional browsers or two-Device native convergence without separate real-backend evidence.

## Further Notes

Current evidence shows that the manual first-upload UI can stop with a Storage authorization error before exchange. The existing end-to-end workflow then performs administrative Selection setup. That workflow is not acceptable evidence for the desired automatic behavior.

Completion requires a clean sign-in-only path to succeed without administrative repair during the test. Remote ciphertext and subsequent updates are mandatory evidence. A Resource catalog entry, successful token exchange, WebSocket attach, SDK unit test, or removed button alone does not complete this specification.

## Comments

- The User directed that synchronization should be automatic background pull/push through the transport.
- The User directed that Password Manager should not know about Devices; Management, Device, and Storage own setup and placement.
- The User directed that there be no backward compatibility, versions, or migrations.
- The User requested a specification only. An initial Storage code edit was reverted before this specification was published.
