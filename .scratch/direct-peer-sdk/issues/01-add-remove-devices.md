# 01: Add and remove devices in Settings

**What to build:** Let a Password Manager User pair two devices with one QR scan or link and a confirmation on each device. The SDK provides local ACL list/add/remove and a watch of approved Peers with presence hints. See the [SDK spec](../spec.md).

**Blocked by:** [Signaling 01 — Join, list, and message a Room](../../peer-signaling/issues/01-join-list-and-message-room.md).

**Status:** ready-for-agent

**Work status:** resolved

- [x] A joins a fresh temporary Room before showing the QR code or link. B joins and sends an addressed JSON request with B's public key. Neither ACL changes on join, scan, or request.
- [x] A confirms B, saves B's key locally, and sends an acknowledgment. B verifies A against the invitation, confirms A, saves A's key locally, and acknowledges. Reject, cancel, and expiry do not add a key on the device that did not confirm.
- [x] Settings lists local approvals, accepts a pasted public key, and removes a device while it is offline. Approvals survive reopen; an absent presence hint does not remove them.
- [x] Two isolated Chromium profiles exercise the exchange against the real room service. The devices leave the exchange Room when done. Pairing does not create a WebRTC connection or attach a store.

## Evidence and limits

- Five production-UI scenarios passed in isolated Chromium profiles with the real signaling binary. The tests checked the temporary Room join and addressed messages, consent on each device, closing both sockets, no peer connections or new vaults, durable approvals and removal, Room phrase selection and presence, rejection on either side, cancel, expiry, lost acknowledgment, ignored unsigned and unrelated introductions, and QR decoding from a simulated camera stream.
- SDK build, test, type check, and lint passed. Password Manager build and lint passed. App type check has three errors in unchanged `vite.config.ts`. The app suite passed 129 of 130 tests; the lock-settings locator timed out on both runs. The offline suite passed two of three; the reopen test looks for `ID:` but the vault selector displays `Encrypted vault`. Real signed-in Storage sync, a physical camera, other browsers, TLS deployment, and cross-tab ACL refresh were not qualified.
- Ticket 03 can call `getDeviceConfig()` from `$lib/devices/device-config`. Use `identity`, `approvals`, and `watchSettings` for `roomId` and `signalingUrl`. Settings currently owns only its presence subscription; the sync coordinator must own its transport and vault scope. No vault data, Installation contract, or signaling server protocol changed. No migration applies.
