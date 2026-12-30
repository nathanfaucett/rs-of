# 47. Link other browsers on each desktop OS

Status: ready-for-agent

Blocked by: [12](12-desktop-macos-windows.md), [44](44-extension-firefox-edge.md), [46](46-desktop-link-chrome.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User links Chrome, Edge, or Firefox on Linux, macOS, or Windows.

## Acceptance checks

- [ ] The app adds host registration for each installed browser and removes it on uninstall or User request.
- [ ] The host accepts only the known extension IDs.
- [ ] The flow from ticket 46 passes for each supported pair of browser and system.
- [ ] Sandboxed Linux browsers work, or the app states the limit.

## Scope and non-goals

Safari uses ticket 45.

## Current evidence

Host manifest locations and ID fields differ by browser and system.
