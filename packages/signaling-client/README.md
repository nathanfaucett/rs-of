# @ofsdk/signaling-client

Browser WebSocket client for the [standalone signaling server](../../services/signaling-server/README.md#v1-websocket-wire-contract). It joins a Room, watches its roster, and sends and receives addressed JSON. It does not derive Room IDs, interpret metadata, approve peers, pair devices, or open WebRTC.

## Check a Room

Build with `pnpm --filter @ofsdk/signaling-client build` from the repository root. Start a [local signaling server](../../services/signaling-server/README.md) and run this in a browser workspace consumer. Use the server's printed base URL.

```ts
import { SignalingRoom } from "@ofsdk/signaling-client";

const room = await SignalingRoom.join("ws://127.0.0.1:8080", crypto.randomUUID());
try {
  console.log(room.peers); // Empty roster in a new Room
} finally {
  room.close();
}
```

This is a private workspace package. Run `pnpm --filter @ofsdk/signaling-client test` and `check` from the repository root.

Join with `SignalingRoom.join(url, roomId, metadata?, signal?)`. The `url` is the server's base URL: scheme, optional `username:password` credentials, host, and optional mount path. Use `wss://signal.example.com` for standalone or `wss://node.example.com/signaling` for Unified. The client appends `/v1/ws` to that base. Use `wss:` for deployment; use `ws:` only on loopback. If the server requires HTTP Basic authentication, include both credentials in the base URL, such as `wss://username:password@signal.example.com`; percent-encode reserved characters. The browser supplies them during the WebSocket upgrade, not in the Room join message. `checkSignalingUrl(baseUrl)` joins a throwaway Room and leaves, so callers can verify a URL before relying on it. Read `peers` for the initial roster and use `watch` for changes. `onMessage` subscribes to messages stamped with the sender's connection ID. Close the Room when done. On disconnect, the Room clears the roster; join again for a fresh connection ID. A send does not acknowledge delivery or queue a retry.

The SDK has a real-process test for roster updates and addressed messages. Set `SIGNALING_SERVER_BIN` to the absolute path of a built `signaling-server` and run `pnpm --filter @ofsdk/sdk test:browser`.

`send()` queues a message locally. It does not confirm delivery. `onError()` reports generic Room errors after join, without a message ID or payload.
