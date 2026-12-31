# 02: Use one group for each application

Status: ready-for-agent

Work status: resolved

Blocked by: 01

Spec: [One way to handle devices](../spec.md)

## What to build

A User pairs a new device with any one of their devices, and all of them then sync with it. Removing it on one device removes it on all.

## Acceptance checks

- [x] Three Chromium profiles sync after two pairings. The profiles that never paired with each other exchange data.
- [x] The group database syncs before other stores, and trust is checked again before they start.
- [x] Removing a device stops its live exchanges on every device that is online. The app says that it keeps its data.
- [x] The approvals list in `BrowserPeerStore` and pairwise approval are deleted.
- [x] Password Manager and Logger contain no group code beyond consent text and UI.

## Scope and evidence

Change `packages/sdk`, `packages/ui`, and the two apps. Keep the invitation flow, WebRTC, and the signaling server. The signaling server gets no trust logic.

## Comments

The SDK keeps a Room-specific SQL database and an in-memory set of active transport permissions. An invitation key permits the initial restore only. The three-profile Chromium test confirmed two invitations, closed the middle profile and exchanged records between the other two. After all three were online again, one member removed the middle profile. The remaining members learned of the removal and continued syncing. The removed profile retained its records and later edits did not cross the trust boundary. The test does not measure cancellation latency for a write already committing.
