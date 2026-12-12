# Direct peer transport

Use `openPeerTransport(options)` to request one connection. On the other endpoint, call `acceptPeerTransport(options)` **before** the request. Both take `{ room, identity, approvals, peer, scope, signal? }`. `peer` is the expected remote public key. Both apps must choose the same `{ protocol, kind, store, version }`. The SDK neither selects nor opens a store. Do not derive permission from Room presence.

Both calls return a `Promise<PeerConnection>`. The connection exposes ordered `send(frame)` and `receive()`, a `closed` signal, a synchronous `canApply()` guard, `role`, and `close()`. Choose the owner **after** admission. For example, on a responder with an already bound SQL database:

```ts
const connection = await acceptPeerTransport(options);
try {
  await database.synchronizeHistory(
    new JsSqlSyncTransport(connection),
    SqlHistoryRole.Responder,
    connection.canApply,
  );
} finally {
  connection.close();
}
```

If both apps call `openPeerTransport`, use `connection.role` (`"initiator"` or `"responder"`) to choose the owner role. Pass the guard to the owner for checks before local publication. A commit already issued can finish. Do not use this SQL history example for unbound vault restore or validated replica publication. Other owners can consume the frames without importing SQL.

Use one attempt at a time per approved peer. Cancel a pending or active attempt with the caller's signal. Approval removal closes that generation, including pending reads; re-adding the peer requires a fresh attempt. Failures do not retry. An idle responder waits until canceled. Each connect request has a 30-second deadline and requires comparable peer clocks. Established channels do not need the signaling service. An owner frame can contain up to 1 MiB; each endpoint bounds queued bytes (2 MiB), and the receiver allows at most 128 unread frames. Overflow closes the connection instead of silently dropping frames.

Browser qualification uses Chromium on loopback with gathered host ICE candidates. No STUN/TURN deployment, native transport, or WAN connectivity is implied. The suites live in `packages/sdk/browser-tests` and run through the SDK package scripts. With the SQL browser build, SDK and signaling client builds, and the signaling binary available, run from the repository root:

```sh
pnpm --filter @ofsdk/sdk run test:browser
pnpm --filter @ofsdk/sdk run test:browser:owners
```

Use `SIGNALING_SERVER_BIN` to select a binary other than `target/debug/signaling-server`.
