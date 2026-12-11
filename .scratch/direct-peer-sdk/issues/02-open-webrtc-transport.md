# 02: Open a WebRTC transport between approved Peers

**What to build:** Let two browser clients with preconfigured ACLs join a sync Room and exchange history in an existing SQL store over a browser DataChannel. This proves the transport, not the first-vault restore workflow. See the [SDK spec](../spec.md).

**Blocked by:** [Signaling 01 — Join, list, and message a Room](../../peer-signaling/issues/01-join-list-and-message-room.md).

**Status:** ready-for-agent

**Work status:** open

- [ ] The SDK checks both local ACLs through signed connect and accept messages before either side creates WebRTC. One-sided approval, stale acceptance, and replay emit no SDP or ICE.
- [ ] After approval, the SDK uses the same Room send operation for offer and answer, verifies the expected keys on the live channel, and hands ordered frames to the existing SQL sync interface. Wrong store scope or version is rejected before history.
- [ ] Two Chromium clients with the real service and previously bound SQL stores converge after offline edits. Test frame and queue bounds, close before retry, and revocation of later send, receive, and pre-apply work. A commit already issued can finish.
- [ ] The transport does not open stores, schedule a second app worker, or depend on the device settings UI.
