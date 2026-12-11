# 02: Open a WebRTC transport between approved Peers

**What to build:** Let two browser clients with preconfigured ACLs join a sync Room and exchange history in an existing SQL store over a browser DataChannel. This proves the transport, not the first-vault restore workflow. See the [SDK spec](../spec.md).

**Blocked by:** [Signaling 01 — Join, list, and message a Room](../../peer-signaling/issues/01-join-list-and-message-room.md).

**Status:** ready-for-agent

**Work status:** resolved

- [x] The SDK checks both local ACLs through signed connect and accept messages before either side creates WebRTC. One-sided approval, stale acceptance, and replay emit no SDP or ICE.
- [x] After approval, the SDK uses the same Room send operation for offer and answer, verifies the expected keys on the live channel, and hands ordered frames to the existing SQL sync interface. Wrong store scope or version is rejected before history.
- [x] Two Chromium clients with the real service and previously bound SQL stores converge after offline edits. Test frame and queue bounds, close before retry, and revocation of later send, receive, and pre-apply work. A commit already issued can finish.
- [x] The transport does not open stores, schedule a second app worker, or depend on the device settings UI.

## Comments

- `tests/direct-peer-sdk/peer.pw.mjs`: 18 Chromium cases passed with isolated browser contexts, the real loopback signaling process, and the browser SQL WASM owner. Reopened, previously synchronized SQL handles converged after disconnected edits. History exchange continued after both Room sockets closed.
- Exercised one-sided ACLs in both directions, signed request/accept expiry and replay, scope/key mismatch, substituted SDP, invalid live fingerprint proof, simultaneous opens, negotiation cancellation and retry, frame and queue limits, and removal/re-add at send, receive, and SQL pre-apply.
- SDK build, type check, lint, and unit tests passed. No change to SQL, the signaling service/client, or a stored format. The app selects the peer and exact scope with `acceptPeerTransport` before attaching its owner. This does not qualify vault restore, KV/filesystem owners, WAN, or other browsers.
