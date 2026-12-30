# Shared app experience for Password Manager, Logger, and Management

Status: ready-for-agent

Work status: resolved

## Problem Statement

Users cannot always tell which data stays local, what sign-in or Room setup will share, or what to do when sync stops. Status icons give little visible detail on touch screens. A failed sign-in offers different recovery options in Password Manager and Logger. Shared controls also behave inconsistently: some collapsed navigation controls lose their accessible name, some grouped fields do not announce help or errors, and long dialogs depend on each app to fit the viewport.

The apps already share a design system, and Password Manager and Logger already share the SDK sync machinery. Duplicated browser setup and inconsistent use of the existing interfaces cause drift. The data models and sync policies are not interchangeable.

This work supports M2 and M3 in the [product goal](../../docs/goal.md). It does not qualify new sync behavior.

## Solution

Use the existing design system in all three apps. Make Settings answer three questions: **What is on this device? What is syncing? What should I do next?** Keep navigation status compact. Before an action changes the sync scope, identify the affected vault or workspace and explain what happens to local data and existing sync paths. Let Users return to local work after a sign-in failure in Password Manager and Logger.

Share browser setup mechanics where they already repeat. Keep sync policy and data ownership in each app. Keep Management an Installation operator UI over backend service APIs.

## User Stories

1. As a Password Manager User, I want to create and use a local vault without a network or account, so that sync setup does not block local work.
2. As a Logger User, I want to create Logs and Entries without a network or account, so that I can record information immediately.
3. As a Password Manager User, I want to know that sign-in alone does not upload my local vault, so that I can choose whether to link it.
4. As a Logger User, I want to know before first sign-in that the account can claim the default workspace and sync its records and images, so that I can choose the correct account.
5. As a returning Logger User, I want to see which account owns the workspace I am editing, even when signed out, so that I know where my offline edits belong.
6. As a Password Manager User, I want Room setup to name the vault it binds and say that an existing Storage attachment stays active, so that I know which history can travel on each path.
7. As a Logger User, I want Room setup to identify the affected workspace and explain that Storage exchange stops, so that I can choose the intended sync path.
8. As a User of either local-first app, I want to distinguish a paired peer, an active Room binding, and a completed exchange, so that I do not mistake pairing for data delivery.
9. As a User of either local-first app, I want visible sync status and a recovery action in Settings, so that I do not need to hover over an icon or read technical errors.
10. As a Logger User, I want separate information about records and images when one is not ready, so that a received Entry does not imply its image is available.
11. As a Password Manager User, I want to know when the current vault has a sync problem and whether my edit is still local, so that I can act without discarding it.
12. As a User of either local-first app, I want to retry a failed sign-in or return to local work, so that an unavailable server does not trap me on the callback screen.
13. As a User of either local-first app, I want offline setup errors to explain how to retry without clearing site data, so that I do not lose local work.
14. As a keyboard or screen-reader User, I want named controls, a working skip link, and visible focus in both navigation modes, so that I can navigate with the rail open or collapsed.
15. As a User completing a form, I want labels, help, and errors associated with the affected field or group, so that I can correct the first invalid input.
16. As a User on a small screen, I want long dialogs to scroll without hiding their actions, so that I can finish or cancel them.
17. As an Installation operator, I want the same controls and feedback as in the local-first apps, so that setup and administration feel familiar.
18. As an Installation operator, I want Device approval, desired Selection, and observed Replica readiness to remain distinct, so that I do not assume an approved Device holds a usable copy.

## Implementation Decisions

### 1. Sync settings and recovery

- Reuse `DeviceSettings`, `SyncServerSettings`, and `SyncStatus` from `@ofsdk/ui`. Apps supply scope, state, consequences, and recovery actions. Keep the compact indicators in navigation; show labeled status and actions in Settings. Distinguish local-only, inactive, waiting, exchanging, complete, and needs-attention states where applicable. A completed exchange reports observed progress, not a guarantee about another Device's current copy.
- Password Manager keeps explicit vault linking, separate account identity restore, and vault lock behavior. Direct sync binds one vault and does not detach its Storage exchange. Report errors for the affected vault without exposing protected values. Sign-out keeps local vaults but ends the unlock session.
- Logger keeps its account-to-workspace mapping and first-account claim. A Room binds the active workspace's SQL records and File System images and stops Storage exchange for that profile. Show the consequence before the binding changes and how to turn off device sync if the User wants to return to server sync. Report a workspace as synced only when both parts have completed their current work. Sign-out keeps the active workspace editable offline.
- Share the sign-in callback presentation, not callback and credential handling. Prevent duplicate retries and announce progress. Offer a local return in Password Manager and Logger. Management retains its own redirect and popup completion behavior; it has no local-data fallback.

### 2. Shared UI defaults

- Extend `@ofsdk/ui`; do not create a second design system. Keep the existing accent palettes, routes, breakpoints, and app-specific actions. Share semantic colors and interaction rules for light and dark modes.
- Keep all navigation controls named when they become icon-only. Provide one skip link to the main landmark per rendered frame. Preserve visible focus and active page indication.
- Make `FormField` honor its supplied ID and support correct labels, descriptions, and errors for both individual controls and groups. On failed custom validation, move focus to the first invalid control or group. Keep validation rules with the app.
- Set shared dialog viewport and scrolling defaults; keep actions reachable on a short viewport and preserve focus return on close. Use consistent loading, empty, and error patterns in the touched flows. Announce meaningful status changes and honor reduced motion.
- Management retains Node Create/Join, Device approval, service configuration, and Storage administration. Use shared presentation for these flows without replacing OIDC, generated clients, or native host controls. A saved Selection does not grant Resource access or prove Replica readiness. Show **Unknown** when the Node cannot verify a Replica.

### 3. Browser setup reuse and compatibility

- Share Node URL preference mechanics between Password Manager and Logger. Keep their existing keys, defaults, validation behavior, and app-specific SDK session reactions. Share identical SDK option mapping only where doing so removes duplication without moving lifecycle policy out of the apps.
- Build on `prepareOffline` for common asset checks and notices. If extracting service-worker cache mechanics, keep cache keys, route fallback rules, update behavior, and the Password Manager extension exemption. Keep app-specific recovery copy that prevents data loss.
- Use the existing SQL, File System, and SDK interfaces as applicable. Do not introduce a common app repository or sync coordinator. Preserve persisted formats and identifiers, OAuth Client context, Resource mappings, and wire contracts. No migration, compatibility shim, or backend contract change is needed.

## Testing Decisions

Use existing browser entry points as the main test seam. Assert what a User can see and do, and what data reaches an authorized destination. Do not assert private coordinator state or add a new test-only interface. Use focused package tests for deterministic preference and UI contracts that are hard to isolate through the apps.

- **Browser UI:** In each app, check narrow and desktop layouts, light and dark themes, keyboard navigation with a collapsed rail, one working skip link, visible focus, form error associations, and long-dialog scroll and focus return. Use existing Password Manager focus/layout tests and Logger dialog tests as examples. Verify status text without hover and check announcements with assistive technology.
- **Browser offline and sign-in:** In both local-first apps, check first use, offline reload, failed sign-in retry and local return, and offline setup failure without a site-data reset. Cover each app's existing navigation fallback after any service-worker refactor. Preserve Management's existing callback completion behavior.
- **Browser sync:** Extend existing Chromium suites to check the scope and consequences shown before linking or Room binding. Keep the real-Node checks for Password Manager's explicit link and concurrent Storage and Direct exchange. Keep Logger's workspace isolation, Storage stopped after a Room claim and restart, and delayed image delivery. Check that Settings explains partial completion and that local edits remain available.
- **Management composition:** Use the existing Unified Node Create/Join, approval, and Storage Selection workflow. Verify that saving Selection does not show Replica readiness as complete and that unverifiable remote readiness remains **Unknown**. Preserve existing operator and native-host tests.
- **Package checks:** Cover preference persistence, invalid values, reset to default, and app-key isolation at the shared interface. Build and check affected packages and all three apps before running browser suites against the built workspace artifacts.

## Out of Scope

- A common app shell, a second design system, or identical branding and navigation across all apps.
- New data stores, changes to vault protection or sharing policy, automatic vault linking, or changes to Logger's workspace claim and Room rules.
- Backend API, Resource ownership, Device approval, Selection, replication, or wire changes. Management does not become an `ApplicationSdk` consumer.
- New browser, desktop, WAN, or offline convergence support claims.

## Further Notes

- Start with shared settings feedback and the shared UI fixes. Follow with browser setup deduplication. No dependency on a SQL or File System protocol change; reuse the existing workspace packages, generated clients, and Chromium/Unified Node fixtures.
- Current evidence: [shared UI](../../packages/ui/README.md), [SDK ownership and sync contracts](../../packages/sdk/README.md), [Password Manager workflows](../../apps/password-manager/README.md), [Logger workflows](../../apps/logger/README.md), and [Management Replica readiness](../../apps/management/src/lib/common/state/replicaReadiness.ts).
- Source and test inspection support this spec. Browser suites and assistive-technology checks were not run during discovery.

## Comments

Resolved tickets 01–05. The existing data formats, storage keys, wire protocols, and sync policies remain unchanged. Package builds, affected lint and type checks, focused Chromium workflows, and the two-Node transfer check passed. Some browser checks required isolated retries. The Password Manager folder deletion and session watcher tests passed after they were updated to wait for asynchronous commit notifications. Screen-reader output and the full theme and viewport matrix remain unverified.
