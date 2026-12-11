# 01: Add and remove devices in Settings

**What to build:** Let a Password Manager User pair two devices with one QR scan or link and a confirmation on each device. The SDK provides local ACL list/add/remove and a watch of approved Peers with presence hints. See the [SDK spec](../spec.md).

**Blocked by:** [Signaling 01 — Join, list, and message a Room](../../peer-signaling/issues/01-join-list-and-message-room.md).

**Status:** ready-for-agent

**Work status:** open

- [ ] A joins a fresh temporary Room before showing the QR code or link. B joins and sends an addressed JSON request with B's public key. Neither ACL changes on join, scan, or request.
- [ ] A confirms B, saves B's key locally, and sends an acknowledgment. B verifies A against the invitation, confirms A, saves A's key locally, and acknowledges. Reject, cancel, and expiry do not add a key on the device that did not confirm.
- [ ] Settings lists local approvals, accepts a pasted public key, and removes a device while it is offline. Approvals survive reopen; an absent presence hint does not remove them.
- [ ] Two isolated Chromium profiles exercise the exchange against the real room service. The devices leave the exchange Room when done. Pairing does not create a WebRTC connection or attach a store.
