# 01: Join, list, and message a Room

**What to build:** Run a standalone [signaling server](../spec.md) so clients can join a Room, see live connections and their metadata, and send small messages to another connection in that Room.

**Blocked by:** None (can start immediately after triage).

**Status:** ready-for-agent

**Work status:** in progress

- [ ] The public WebSocket interface joins a Room, assigns a connection ID, and provides the roster and join/leave updates. Disconnect or heartbeat timeout removes the connection; reconnect gets a fresh ID.
- [ ] A client can send the same kind of addressed message for a public-key introduction or an SDP exchange. The server supplies the sender ID, forwards the payload unchanged, and does not deliver outside the Room.
- [ ] An unavailable target returns a bounded error. No offline queue, pairing endpoint, key verification, ACLs, or WebRTC state.
- [ ] A real-process test checks Room isolation, roster changes, delivery, and configured frame, connection, and queue limits. Logs do not contain raw metadata or payloads.
