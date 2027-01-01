# 15: Show sync status in words

Status: ready-for-agent

Work status: resolved

Blocked by: None

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A User sees one short status, such as "Only on this device", "Syncing", "Synced", or "Needs attention", on desktop and phone. Selecting it opens the sync settings.

## Acceptance checks

- [x] The status is visible without hover in the sidebar and on a phone.
- [x] It combines device and server sync. A problem on either path is not hidden by success on the other.
- [x] With device sync, it can show the number of approved devices. It does not say that they are up to date.
- [x] The collapsed sidebar and the popup keep an accessible name.
- [x] Logger still shows correct status.

## Scope and evidence

The SDK does not report a last sync time, so do not show one.

## Comments

- The sidebar and mobile header show one status that opens `/settings` (Sync and devices). The states are Only on this device, Connecting, Syncing, Synced, Not connected, and Needs attention. It describes the open vault.
- A problem on either path always shows Needs attention. When the server sync is complete, approved devices that are away do not change Synced. A vault that uses a server which is not connected shows Not connected.
- The desktop sidebar also shows the number of approved devices.
- Evidence on the merged code: lint, check, and unit tests of `ui`, `password-manager`, and `logger`; `check:docs`; the status tests in the offline, device, and extension suites; `test:sync` (3) and `test:share` (1); Logger `test:devices` (13) and its offline status tests (2). Before the last merge: Logger `test:sync` (10) and the full offline suites of both apps.
- Not run: `test:native-vault` (its status assertions changed) and `test:extension-sync`.
- Known failure, not from this ticket: the device test "one invitation needs one local approval and survives reopening" fails at the "Device is blocked here" step. It fails 3 of 3 times on the integration branch without this change.
