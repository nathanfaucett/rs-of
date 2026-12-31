# 04: Tell Users when a vault is only on this device

Status: ready-for-agent

Work status: open

Blocked by: None

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A User who opens a vault without device or server sync sees that this device has the only copy, with links to export, add a device, or connect a server.

## Acceptance checks

- [ ] Setup says that the data stays on this device and that the master password cannot be reset.
- [ ] An unsynced vault that contains items shows the notice. A vault with a device sync binding or an account link does not.
- [ ] The User can dismiss the notice. The dismissal survives reload and applies to that vault only.
- [ ] The text does not say that an export is complete or current.
- [ ] The notice works offline and does not cover vault controls.

## Scope and evidence

Backup means Bitwarden export only. Do not add export tracking or reminders.

## Comments
