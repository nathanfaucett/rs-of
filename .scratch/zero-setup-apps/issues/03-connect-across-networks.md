# 03. Connect devices across networks

Status: ready-for-human

Work status: in progress

Blocked by: None

Spec: [Apps that sync without a server to run](../spec.md)

## Outcome

Two browsers on different networks can open the existing WebRTC connection.

## Scope

- Let the SDK accept STUN servers and pass them to `RTCPeerConnection`. Apply them to direct sync for SQL and File System.
- Ship default STUN servers so apps need no configuration. An app can replace or disable them.
- Review the wait for full ICE gathering against the 30-second attempt limit. If it slows connection, send candidates as they arrive.
- Report "devices could not connect" separately from "signaling server unreachable".

Non-goals: TURN servers, or changing approval, message signing, or the signaling protocol.

## Acceptance

- [ ] Two browsers on different networks, such as home Wi-Fi and mobile data, sync SQL and a photo in both directions. Record browsers and networks.
- [x] An automated test checks that configured STUN servers reach the connection. CI does not depend on public STUN servers.
- [x] Same-network and loopback sync still work, including when STUN is unreachable.
- [x] When a network blocks the connection, the app says so and local editing still works.
- [x] Update the direct peer transport guide with the defaults, overrides, and what a STUN server can see.

## Current evidence

[`peer-transport.ts`](../../../packages/sdk/src/peer-transport.ts) calls `new RTCPeerConnection()` with no ICE servers and sends the description only after gathering completes. Browser tests cover loopback only.

## Comments

The code, automated tests, and guide are done. Remaining: a person must sync two browsers on different networks. [Ticket 06](06-published-apps-acceptance.md) includes that check.
