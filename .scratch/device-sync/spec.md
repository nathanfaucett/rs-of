# Independent Device Sync and Server Sync

Status: ready-for-agent

Work status: open

Milestones: [M2 — Offline applications and direct sync](../../docs/goal.md#m2--offline-applications-and-direct-sync) and [M3 — Server sync and management](../../docs/goal.md#m3--server-sync-and-management)

## Problem statement

Logger makes users leave a Room to resume Server Sync. Offline members can delay file transfers between online devices. A successful transfer can hide a failure with another peer. The SDK lacks direct KV sync. These findings come from source review. Runtime qualification remains open.

## Solution

Keep one local history per store. Let the app enable either path, both or neither. Device Sync means account-free Direct Sync within one application Device Group. It requires both apps to run at the same time with a working peer connection. Server Sync lets authorized apps exchange through persistent Storage at different times.

## User stories

1. As a User, I want to edit offline and reopen my data without signing in.
2. As a User, I want to pair once per app so another trusted device can join without separate invitations from every member.
3. As a User, I want online devices to exchange records and photos while another device is off.
4. As a User, I want interrupted transfers to resume when I reopen the app.
5. As a User, I want to know which device or store needs attention.
6. As a User, I want to add a Sync Server without breaking pairing or uploading unrelated data.
7. As a User, I want to sign out or remove a device without losing local edits.
8. As a User, I want to restore from Storage when all other devices are closed.
9. As a developer, I want to select local SQL, KV and File System stores once and reuse their history on both paths.

## Implementation decisions

- The app owns store selection, validation, encryption, workspace identity and consent. The SDK owns connections, membership exchange, retries, cancellation, tab coordination and status. Store libraries own reconciliation and checkpoints.
- Keep Device Group membership separate from OIDC and Resource Grants. A Room provides discovery. Check membership before data exchange and invalidate active work when removal is learned. Removing a device does not revoke an account grant or erase offline copies.
- Keep the local device identity usable without an active Room. A shared identity dependency must not start pairing or signaling. Surface failures only on affected capabilities.
- Allow changes from one path to reach the other when both are authorized for the same store. Use existing history and publication checks to avoid echo loops. Never switch the data behind a Room when the account changes.
- Report completed exchanges with connected devices. Never imply an absent device has received changes. Preserve per-store and per-peer failures until resolved or no longer applicable.
- Change owned APIs and formats in place at version 1. No compatibility layer or migration. No persisted format change is planned. Document any required development reset.

## Testing decisions and acceptance

Use existing SDK browser fixtures, reference app workflows and a real local Installation. Assert visible state and persisted results after restart. Use controlled faults for timing cases. All ticket checks below are required for completion.

| Device Sync | Server Sync | Expected result |
| --- | --- | --- |
| Off | Off | Local reads and edits continue |
| On | Off | Approved peers exchange without an account |
| Off | On | Authorized replicas exchange without a Room |
| On | On | Both paths converge on the selected stores |
| Waiting for peers | On | Storage continues independently |
| On | Unavailable | Peers continue independently |
| Unavailable | Unavailable | Edits persist and catch up as paths recover |

## Dependencies and tickets

1. [Run both sync paths on the same local stores](issues/01-independent-lifecycles.md) — can start now.
2. [Keep reachable devices syncing and report failures per peer](issues/02-peer-recovery.md) — can start now.
3. [Sync a local KV database between paired apps](issues/03-direct-kv.md) — after 02.
4. [Keep Logger and Password Manager sync independent](issues/04-reference-apps.md) — after 01 and 02.
5. [Verify convergence and transfer cost across both paths](issues/05-convergence.md) — after 03 and 04.

Coordinate shared SDK and app edits with Storage-backed services 05. That ticket owns authorized Storage attachments, token handling and client cutover. This work owns Device Sync and app coexistence. Only the mixed KV check needs the new signed-in KV attachment. Direct KV can ship independently.

## Out of scope

Node replication, Sync Rules, server authorization changes, remote-only clients, relay deployment, native background execution and immediate revocation on disconnected devices.

## Comments

Source review only. No new runtime results yet.
