# 15: Show sync status in words

Status: ready-for-agent

Work status: open

Blocked by: None

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A User sees one short status, such as "Only on this device", "Syncing", "Synced", or "Needs attention", on desktop and phone. Selecting it opens the sync settings.

## Acceptance checks

- [ ] The status is visible without hover in the sidebar and on a phone.
- [ ] It combines device and server sync. A problem on either path is not hidden by success on the other.
- [ ] With device sync, it can show the number of approved devices. It does not say that they are up to date.
- [ ] The collapsed sidebar and the popup keep an accessible name.
- [ ] Logger still shows correct status.

## Scope and evidence

The SDK does not report a last sync time, so do not show one.

## Comments
