# 40. Use passkeys on iOS

Status: ready-for-agent

Blocked by: [34](34-ios-save.md), [38](38-passkeys-extension.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User creates a passkey on iOS or signs in there with a passkey from another client.

## Acceptance checks

- [ ] The AutoFill extension creates passkeys through the outbox and uses them from the snapshot.
- [ ] Passkey entries appear in system suggestions.
- [ ] The system origin and relying party data are checked.
- [ ] A passkey created in Chrome desktop signs in on iOS, and the reverse, after sync.
- [ ] One physical device passes.

## Scope and non-goals

iOS 17 and later.

## Current evidence

No native Password Manager app exists.
