# Simple Peer Signaling Server

Status: ready-for-agent

Work status: resolved

## Problem Statement

Peers need to find each other and exchange small setup messages before they can connect directly. They do not need a server that manages pairing, verifies approvals, or knows WebRTC negotiation state.

## Solution

Provide one small room service. A client joins a Room, sees who is connected and their metadata, and sends a small message to another connection in that Room. The same operation carries a public key during device discovery or SDP during WebRTC setup. The service does not interpret either payload. The [Direct Peer SDK](../direct-peer-sdk/spec.md) owns what those messages mean.

## User Stories

1. As a User, I want my clients with the same Room phrase to find each other without an account, so that I do not copy network addresses.
2. As a User, I want the room list to change when clients connect or leave, so that I can see who is available.
3. As a User, I want B's public key to reach A after I scan A's invitation and confirm, so that I do not need a second scan.
4. As a developer, I want to join a Room with a small metadata object, so that peers can show or identify my connection.
5. As a developer, I want to send a small message to one Room peer, so that I can exchange keys or WebRTC descriptions without a separate server interface for each.
6. As a developer, I want disconnected recipients to be unavailable rather than queued, so that I can make a fresh attempt on reconnect.
7. As an operator, I want a single process with bounded transient state and no database or account services, so that I can deploy it independently.

## Implementation Decisions

- Use one versioned WebSocket protocol over TLS. A socket joins one Room and gets a server-assigned connection ID. The server sends the current Room roster and updates on join and leave. Entries contain the connection ID and a small client-supplied metadata object. Metadata may contain a public key or a display hint; it is visible in the Room and is not verified identity.
- Clients derive Room IDs locally as specified by the SDK. The server accepts a v1 Room ID as 64 lowercase hex digits; it never receives or decodes the mnemonic. There is no global Room list. A Room ID is a discovery address, not a data permission.
- A joined socket sends a bounded JSON payload addressed to another connected ID in the same Room. The server stamps the actual sender's connection ID, checks the destination and size, and forwards the payload unchanged. No broadcast of addressed messages, message history, durable queue, or retry on behalf of the sender. Report an unavailable destination without echoing the payload.
- The server does not have pairing routes, invitation slots, key challenges, separate leases, or WebRTC attempt state. It does not validate key ownership, approve a Peer, or inspect message types such as key introduction, connect, accept, offer, or answer. The same send operation serves all of them. Once WebRTC is connected, a signaling outage does not close it.
- Keep roster and routing state in memory. Remove disconnected or timed-out sockets and empty Rooms. Bound frame size before buffering, metadata size, connections and Rooms, send rate, and queued bytes per socket. Disconnect a slow recipient rather than queue without limit. Use heartbeat timeout to remove dead connections; a reconnect gets a new connection ID. Document defaults and test the configured limits.
- Use bounded generic errors and sanitized logs. Do not log raw metadata or payloads, SDP, keys, or proof material. A Room participant can read roster metadata, and the server can see the metadata, messages, addresses, and timing. Do not send private keys, mnemonics, ACLs, or application history. The service does not relay the WebRTC data stream or issue TURN credentials.
- Reuse the existing HTTP server stack when practical. Ship one standalone service with no dependency on the SDK, Iroh, data packages, or Installation services.

## Testing Decisions

- Use the public WebSocket interface against the standalone process. Join two clients in one Room and a third in another. Check rosters, metadata, live join/leave, sender stamping, and exact addressed forwarding of both a sample key message and an SDP message. Confirm no cross-Room visibility or delivery.
- Check disconnect, reconnect, unavailable destination, malformed and oversized messages, and capacity and slow-recipient limits. Confirm the server does not log payloads. Test externally visible behavior, not its internal data structures.
- The [SDK's browser acceptance](../direct-peer-sdk/spec.md#testing-decisions) covers QR or link enrollment, mutual approval, and actual WebRTC. The server test neither knows nor proves these policies.

## Out of Scope

- Invitation handling, identity verification, device settings, ACLs, WebRTC state, or access to SQL, KV, or File System data.
- Accounts, database-backed presence, offline delivery, TURN hosting, and multi-instance routing.

## Further Notes

The service can be implemented and tested independently of the SDK.
