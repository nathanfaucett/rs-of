# 04: Tell Users when a vault is only on this device

Status: ready-for-agent

Work status: resolved

Blocked by: None

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A User who opens a vault without device or server sync sees that this device has the only copy, with links to export, add a device, or connect a server.

## Acceptance checks

- [x] Setup says that the data stays on this device and that the master password cannot be reset.
- [x] An unsynced vault that contains items shows the notice. A vault with a device sync binding or an account link does not.
- [x] The User can dismiss the notice. The dismissal survives reload and applies to that vault only.
- [x] The text does not say that an export is complete or current.
- [x] The notice works offline and does not cover vault controls.

## Scope and evidence

Backup means Bitwarden export only. Do not add export tracking or reminders.

## Comments

- The notice is at the top of the item list and scrolls with it. `application.localOnly` holds the local-only test. It stays false until the sync bindings are known. In the extension, sign-in also counts as sync, because the worker syncs each vault without an account link.
- The dismissal is in the local settings, by vault ID.
- "Add a device" and "Connect a server" both open Settings, Sync and devices.
- Passed after the merge of `9b9b90f2e`: lint, check, 351 unit tests, and the affected offline, extension, device, and account-link sync tests. The offline test checks 1280, 390, and 320 px widths, keyboard dismissal, and focus. Screenshots were examined at desktop width in dark mode and phone width in light mode.
- The device test "one invitation needs one local approval and survives reopening" fails. It fails the same way on `9b9b90f2e` without this ticket ("Device is blocked here" does not show).
- Not run after that merge: the full browser suites, `test:share`, and `test:native-vault`. Extension sign-in hiding the notice has no browser test.
