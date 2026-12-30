# 12. Run the app on macOS and Windows

Status: ready-for-agent

Blocked by: [10](10-desktop-local-vault.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A macOS or Windows User runs the same local vault flow.

## Acceptance checks

- [ ] CI builds and starts the app on macOS and Windows and runs the flow from ticket 10.
- [ ] File access, app data location, window behavior, and restart follow each system.
- [ ] Forced stop during a save keeps the vault readable on each system.

## Scope and non-goals

Unsigned builds only. Ticket 65 owns installers and signing.

## Current evidence

The Management app has no macOS or Windows CI build.
