# 02: Use one group for each application

Status: ready-for-agent

Work status: open

Blocked by: 01, and the SDK device sync that is on local `main`

Spec: [One way to handle devices](../spec.md)

## What to build

A User pairs a new device with any one of their devices, and all of them then sync with it. Removing it on one device removes it on all.

## Acceptance checks

- [ ] Three Chromium profiles sync after two pairings. The profiles that never paired with each other exchange data.
- [ ] The group database syncs before other stores, and trust is checked again before they start.
- [ ] Removing a device stops its live exchanges on every device that is online. The app says that it keeps its data.
- [ ] The approvals list in `BrowserPeerStore` and pairwise approval are deleted.
- [ ] Password Manager and Logger contain no group code beyond consent text and UI.

## Scope and evidence

Change `packages/sdk`, `packages/ui`, and the two apps. Keep the invitation flow, WebRTC, and the signaling server. The signaling server gets no trust logic.

## Comments
