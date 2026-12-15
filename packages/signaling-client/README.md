# @ofsdk/signaling-client

Browser WebSocket client for the [standalone signaling server](../../services/signaling-server/README.md#v1-websocket-wire-contract). It joins a Room, watches its roster, and sends and receives addressed JSON. It does not derive Room IDs, interpret metadata, approve peers, pair devices, or open WebRTC.

Join with `SignalingRoom.join(url, roomId, metadata?, signal?)`. Use `/v1/ws` for standalone signaling or `/signaling/v1/ws` for Unified. Use `wss:` for deployment; use `ws:` only on loopback. If the server requires HTTP Basic authentication, include both credentials in the URL, such as `wss://username:password@signal.example.com/v1/ws`; percent-encode reserved characters. The browser supplies them during the WebSocket upgrade, not in the Room join message. Read `peers` for the initial roster and use `watch` for changes. `onMessage` subscribes to messages stamped with the sender's connection ID. Close the Room when done. On disconnect, the Room clears the roster; join again for a fresh connection ID. A send does not acknowledge delivery or queue a retry.

The SDK has a real-process test for roster updates and addressed messages. Set `SIGNALING_SERVER_BIN` to the absolute path of a built `signaling-server` and run `pnpm --filter @ofsdk/sdk test`.

`send()` queues a message locally. It does not confirm delivery. `onError()` reports generic Room errors after join, without a message ID or payload.
