# 21. Connect across networks

Status: ready-for-agent

Blocked by: [07](07-sync-all-vaults.md), [20](20-desktop-direct-sync.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User's device on one network syncs with a device on another.

## Acceptance checks

- [ ] Web, extension, and desktop accept STUN and TURN servers. An invitation can carry them.
- [ ] The default list is empty unless a build or Node supplies one. The UI explains the limit.
- [ ] Two isolated networks converge through TURN. A second test uses STUN where NAT permits it.
- [ ] A device that changes network reconnects without User action.
- [ ] Status separates signaling unreachable, peer offline, and no network path.
- [ ] Documentation lists the metadata that signaling and relay operators can see.

## Scope and non-goals

Use an existing TURN server in tests. Do not write one.

## Current evidence

The browser client opens connections with no ICE servers.
