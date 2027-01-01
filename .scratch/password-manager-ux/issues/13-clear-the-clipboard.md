# 13: Clear copied secrets from the clipboard

Status: ready-for-agent

Work status: open

Blocked by: 08

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A copied password leaves the clipboard after 60 seconds or on lock, when the platform lets the app check it safely.

## Acceptance checks

- [ ] The app clears only a value that it copied and that is still on the clipboard.
- [ ] If the app cannot check without a new prompt or permission, it leaves the clipboard unchanged.
- [ ] The copy message says whether the value will be cleared.
- [ ] A username copy is not cleared.
- [ ] The supported result for web, extension, Linux, and Android is recorded in the README.

## Scope and evidence

Browser clipboard reads can need permission and focus. Check each platform first. If none can do this safely, report that and close the ticket without a partial feature.

## Comments
