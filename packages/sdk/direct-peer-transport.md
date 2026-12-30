# Direct peer transport

Use `openPeerTransport(options)` to request one connection. On the other endpoint, call `acceptPeerTransport(options)` **before** the request. Both take `{ room, identity, approvals, peer, scope, signal? }`. `peer` is the expected remote public key. Both apps must choose the same scope fields `protocol`, `kind`, and `store`. SQL also binds its protocol version. The SDK neither selects nor opens a store. Do not derive permission from Room presence.

Both calls return a `Promise<PeerConnection>`. The connection exposes ordered `send(frame)` and `receive()`, a `closed` signal, a synchronous `canApply()` guard, `role`, and `close()`. Choose the owner **after** admission. For example, on a responder with an already bound SQL database:

```ts
const connection = await acceptPeerTransport(options);
try {
  await database.synchronizeHistory(connection, connection.role);
} finally {
  connection.close();
}
```

`connection.role` also works when both apps call `openPeerTransport`. KV uses the same call as SQL. For File System metadata, use `fileSystem.exchangeMetadata(peerId, connection, connection.role)`. Each owner checks `connection.canApply()` before using the transport and before local publication. A commit already issued can finish. Do not use this SQL history example for unbound vault restore or validated replica publication. Other owners can consume the frames without importing SQL.

Use one attempt at a time per approved peer and scope. Different scopes for the same peer, such as a SQL history scope and a File System scope, open in parallel; a second attempt for the same scope fails immediately. Cancel a pending or active attempt with the caller's signal. Approval removal closes that generation, including pending reads; re-adding the peer requires a fresh attempt. Failures do not retry. An idle responder waits until canceled. An opener closes a connect request that no device answers within two seconds: the approving device may register its answer path after the request was delivered, and the session keeps one attempt per approved Peer for another probe. After acceptance, the handshake keeps its deadline until the channel is ready. If the selected peer leaves the Room during negotiation, the attempt closes and releases its scope for a retry. Established channels do not need the signaling service. An owner frame can contain up to 1 MiB. The reader acknowledges each frame that it takes. `send()` waits while 128 frames or 2 MiB are unread, so a fast sender does not fill the queue of a slow reader. Both ends must not send more than that window at the same time without a `receive()`. A receiver closes the connection if a peer exceeds the window, instead of silently dropping frames.

## Presence hints

`watchPeerPresence(options, listener)` joins one Room and reports the approved list with presence hints. The SDK owns the Room, so no application imports the signaling client. `parseSignalingUrl` is re-exported so an application can validate and normalize a User-entered signaling server base URL with the same rules the Room join uses. The base URL carries the scheme, optional `username:password` credentials for a protected signaling upgrade (both or neither), and no path, query, or fragment; the SDK appends the WebSocket path itself.

## Direct-sync session

Use `startDirectSyncSession(options)` to stop orchestrating the Room from application code. The caller gives a signaling URL, Room ID, Peer identity and approvals, the caller-supplied scope, and an `onTransport(transport, peer)` owner callback. The SDK joins the Room, reconnects with backoff after room loss, wakes on browser `online` events, runs at most one attempt per approved Peer (opener when the local public key is lower, listener otherwise), cancels obsolete opens, and reports a status surface: `watch(listener)` receives the current state (`joining`, `joined`, `stopped`) plus per-Peer presence and attempt state, and `stop()` closes the session.

One-shot owners can pass `watchChanges` to subscribe to local changes. In this mode either device can start an exchange, and an approved request wakes an idle peer. Room changes and browser reconnect also trigger exchanges; closing a successful exchange does not trigger another one.

The status also carries `signaling` (`connecting` or `unreachable`). A Room meets only on a signaling server, so the first failed join reports `unreachable` at once and the session keeps retrying with backoff; a later successful join returns it to `connecting`. Show that state to the person instead of a permanent "Connecting…".

The session never selects or opens a store, never derives the scope from Room membership, and never interprets history. Mutual approval is still required before any WebRTC; every admitted transport comes from the signed connect/accept flow. A late result from a canceled or obsolete open is closed, never handed to the owner. Approval removal cancels pending opens and active sessions for that key immediately, without waiting for the Peer or signaling. With this manager, applications no longer import the signaling client for direct sync.

Browser qualification uses Chromium on loopback with gathered host ICE candidates. No STUN/TURN deployment, native transport, or WAN connectivity is implied.

The suites live in `packages/sdk/browser-tests` and run through the SDK package scripts. CI runs them with the SQL, KV, and SDK package suites in the `browser-tests` job. With the SQL browser build, SDK and signaling client builds, and the signaling binary available, run from the repository root:

```sh
pnpm --filter @ofsdk/sdk run test:browser
```

Use `SIGNALING_SERVER_BIN` to select a binary other than `target/debug/signaling-server`.
