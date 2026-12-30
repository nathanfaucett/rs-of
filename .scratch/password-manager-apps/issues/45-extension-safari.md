# 45. Support Safari

Status: ready-for-agent

Blocked by: [12](12-desktop-macos-windows.md), [33](33-ios-fill.md), [44](44-extension-firefox-edge.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A Safari User on macOS, iPhone, or iPad uses the extension with the vault in the installed app.

## Acceptance checks

- [ ] The extension ships inside the macOS and iOS apps.
- [ ] It uses the native store or iOS snapshot. It makes no second vault.
- [ ] Unlock, lock, fill, and generate work. Save works where the platform path supports it.
- [ ] The app shows how to enable the extension and its status.
- [ ] A recorded macOS and device run passes.

## Scope and non-goals

iOS save uses the outbox when ticket 34 is complete.

## Current evidence

No Safari package exists.
