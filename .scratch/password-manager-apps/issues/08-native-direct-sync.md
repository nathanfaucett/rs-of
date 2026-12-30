# 08. Sync a native client directly with peers

Status: ready-for-agent

Blocked by: [04](04-cross-platform-sql-staging.md), [05](05-desktop-app-and-native-store.md), [SQL sync 05](../../sql-sync/issues/05-unified-delta-staging-migrations-and-publication.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Let a desktop User pair with a browser, extension, or another desktop and sync with no account.

## Acceptance checks

- [ ] Before the full build, a prototype opens a data channel between a Rust WebRTC library and Chromium and builds for Android and iOS. Record the choice and the rejected options in this ticket.
- [ ] The Rust client implements the existing Room, pairing invitation, signed approval, and frame protocols with no wire change. Shared vectors cover signatures and Room IDs.
- [ ] The device key is in the OS credential store.
- [ ] Pairing works by QR code, link, or typed code. Each side shows the same device code before approval.
- [ ] Native with web, native with extension, and native with native converge after offline edits.
- [ ] Sync works while the vault is locked. It needs no vault key or master password.
- [ ] Removal of a device closes its connection and refuses later attempts.
- [ ] An unapproved peer in the same Room gets no vault data and no vault list.
- [ ] The webview process does not need WebRTC on any OS.

## Scope and non-goals

Owns a reusable Rust direct peer crate. Non-goals: several vaults for each Room (ticket 09) and different networks (ticket 10).

## Current evidence

The protocol lives in `packages/sdk/src/peer-*.ts` and `services/signaling-service`. The frame limit and backpressure change in the KV sync redesign; use the current contract.
