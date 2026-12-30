# Signaling server

This standalone process provides transient Room presence and addressed setup messages. It does not use an account service, Installation, database, or SDK. It does not verify metadata, approve peers, relay application data, or manage WebRTC state. Deployment starts with empty Rooms; restart drops all connections and creates no persisted data.

`signaling-server` owns the WebSocket endpoint and connection lifecycle. `signaling-service` owns in-memory Room state, rosters, and message routing. The [signaling client](../../packages/signaling-client/README.md) provides the browser Room interface.

## Deploy

```sh
cargo build --locked --release -p signaling-server
HOST=127.0.0.1 PORT=8080 ./target/release/signaling-server
```

Run it in a container with the [compose example](../../docker-compose.separate.yml) from the repository root:

```sh
docker compose -f docker-compose.separate.yml up -d signal
```

The unified Node serves the same protocol at `/signaling/v1/ws` on the Node origin, so it needs no separate signaling process; see the [Unified endpoint](../unified-server/README.md#peer-signaling).

Run one instance. The process serves plain HTTP on loopback by default. Set `SIGNAL_USERNAME` and `SIGNAL_PASSWORD` together to require HTTP Basic authentication before the WebSocket upgrade. Both values must be nonempty; leave both unset to allow unauthenticated upgrades. Missing or incorrect credentials receive HTTP 401 without a socket. This is one shared service credential, not a User identity or per-Room authorization.

For a password-protected process, start it with both variables set:

```sh
HOST=127.0.0.1 PORT=8080 \
SIGNAL_USERNAME=owner \
SIGNAL_PASSWORD='use-a-long-random-secret' \
./target/release/signaling-server
```

For a password-protected container, pass the same variables to the image:

```sh
docker run -d --name signal --network host \
  -e HOST=127.0.0.1 \
  -e SIGNAL_USERNAME=owner \
  -e SIGNAL_PASSWORD='use-a-long-random-secret' \
  ghcr.io/nathanfaucett/rs-of/signaling-server:main
```

Clients are configured with the server's base URL, such as `wss://username:password@signal.example.com`; the client appends `/v1/ws`. Percent-encode reserved characters in the credentials, so the password `p@ss:word` becomes `wss://owner:p%40ss%3Aword@signal.example.com`.

Terminate TLS at a trusted reverse proxy and expose only `wss://signal.example.com/v1/ws`. For example, with Caddy on the same host:

```caddyfile
signal.example.com {
    handle /v1/ws {
        reverse_proxy 127.0.0.1:8080
    }
    respond 404
}
```

Point DNS at the proxy and provision a trusted certificate. Keep the backend port private. Preserve WebSocket upgrades and set proxy idle timeouts above twice the heartbeat interval. Set connection and request limits at the proxy for HTTP traffic before upgrade; the process connection limits cover WebSocket upgrades and sessions only. Use the optional credentials or operator-side access controls if public Room joins are not wanted; the server does not use the browser `Origin` as authorization. Do not enable frame, body, Authorization-header, or credentialed-URL logging at the proxy.

A Room ID is a discovery address, not authorization. Anyone with the Room ID and any required service credential can join, read metadata, and send messages to its peers. The proxy and server can see addresses, timing, traffic contents, and the Basic credential. Applications that save a credentialed signaling URL keep it in origin-local browser settings. Do not send private keys, mnemonics, ACLs, or application history. The process does not log Room IDs, metadata, payloads, or credentials.

### Client limit behind a proxy

`SIGNAL_CONNECTIONS_PER_CLIENT` limits the sockets of one client, so that one client cannot use every connection or Room. A client is an IPv4 address or an IPv6 `/64` network. The process takes the address from the socket. If the socket comes from an address in `SIGNAL_TRUSTED_PROXIES`, the process reads `X-Forwarded-For` from right to left and uses the first address that is not a trusted proxy. A client can add only entries to the left of that address, so a forged header does not change the result.

The default trusts loopback, which fits a proxy on the same host. If the proxy connects from another address, such as a Docker network gateway, add that address or range. Otherwise all clients share one limit. Do not trust a range that clients can connect from directly.

Devices behind one home or office address share the limit. Each open app tab with device sync uses one socket, and pairing uses one more for a short time.

### Public service

The published applications use `wss://of.nathanfaucett.com/signaling` by default. For a server that anyone can use, start with these limits and watch memory and refused upgrades:

```sh
SIGNAL_CONNECTIONS=1024
SIGNAL_ROOMS=512
SIGNAL_CONNECTIONS_PER_CLIENT=24
SIGNAL_QUEUE_BYTES=131072
```

Keep the client limit much lower than the Room limit. The process still runs as one instance, so these maxima are the capacity of the service.

The operator can see each device's network address, Room ID, public key, connection times, and WebRTC setup messages. These messages include the network addresses that the devices offer each other. The operator cannot see application data or the Room phrase. The operator also cannot join two devices without their approval, because the devices sign their setup messages.

## v1 WebSocket wire contract

Use UTF-8 JSON objects in WebSocket text messages. The path `/v1/ws` selects the version; no subprotocol is required. Optional HTTP Basic authentication happens during the upgrade and does not change these messages. The first text message must be a join:

```json
{
  "type": "join",
  "room": "3f1d9c4e-7a2b-4e58-9c11-2d6f0a8b47e5",
  "metadata": { "label": "Laptop" }
}
```

The Room ID is either 64 lowercase hexadecimal characters or a one-time pairing UUID. Derive it on the client; do not send the phrase. Metadata must be a JSON object and is not a verified identity. A socket joins only one Room. The server sends these presence events:

| Event         | Fields                                                                                         |
| ------------- | ---------------------------------------------------------------------------------------------- |
| `joined`      | `id`: fresh opaque connection ID; `peers`: current roster excluding self, in unspecified order |
| `peer_joined` | `peer`: new roster entry                                                                       |
| `peer_left`   | `id`: departed connection ID                                                                   |

Each roster entry is `{"id":"<connection-id>","metadata":{}}`. Apply the snapshot, then the deltas in receive order. Discard the roster on disconnect and join again to get a new ID.

Send `{"type":"send","to":"<connection-id>","payload":<JSON value>}` to another connection in the same Room. The target receives `{"type":"message","from":"<sender-connection-id>","payload":<JSON value>}`. The server supplies `from` and preserves the payload JSON representation. It does not acknowledge successful sends, retry, broadcast, or deliver to a later connection.

Errors use `{"type":"error","code":"<code>"}` and never echo input:

| Code                | Meaning                                                                |
| ------------------- | ---------------------------------------------------------------------- |
| `invalid_join`      | Invalid first text message, Room ID, or metadata; disconnects          |
| `capacity`          | Room limit reached or initial roster cannot fit the queue; disconnects |
| `invalid_message`   | Malformed text or unsupported operation after join                     |
| `payload_too_large` | Payload exceeds its limit                                              |
| `unavailable`       | Target is self, outside the Room, absent, or cannot accept the message |
| `rate_limit`        | Too many text messages; disconnects                                    |

An upgrade with missing or incorrect required credentials gets HTTP 401 and a Basic challenge. An upgrade over the client limit gets HTTP 429, and one over the total connection limit gets HTTP 503. Invalid WebSocket frames, binary messages, and oversized frames or assembled messages end the session without a JSON response. Reply to WebSocket Ping with a matching Pong; browsers do this automatically. A missing Pong, expired join deadline, or slow write ends the session. Queue overflow disconnects the recipient rather than dropping events and leaving a stale roster. On normal client close, the server flushes its Close reply within the applicable deadline. Abnormal disconnects can occur without a Close frame. Pong and Close replies use the same bounded transport buffer; it allows one maximum-size queued event, its frame header, and one control reply.

## Limits

Set positive integers within the stated maxima. Sizes are UTF-8 bytes, not character counts. Metadata and payload limits count the raw JSON value, including delimiters. Outbound queue limits count serialized JSON events, including the roster; allow enough bytes for the expected roster and largest forwarded message.

| Environment variable            |     Default | Maximum | Applies to                                                                                 |
| ------------------------------- | ----------: | ------: | ------------------------------------------------------------------------------------------ |
| `HOST`                          | `127.0.0.1` |       — | Listen host                                                                                |
| `PORT`                          |      `8080` |       — | Listen port                                                                                |
| `SIGNAL_USERNAME`               |       unset |       — | Optional shared Basic username; set a nonempty username and password together              |
| `SIGNAL_PASSWORD`               |       unset |       — | Optional shared Basic password; set a nonempty username and password together              |
| `SIGNAL_CONNECTIONS`            |         128 |    1024 | Concurrent upgrades and sockets                                                            |
| `SIGNAL_CONNECTIONS_PER_CLIENT` |          16 |    1024 | Concurrent upgrades and sockets of one client                                              |
| `SIGNAL_TRUSTED_PROXIES`        |    loopback |       — | Comma-separated proxy addresses or CIDR ranges whose `X-Forwarded-For` is trusted          |
| `SIGNAL_ROOMS`                  |          64 |    1024 | Live Rooms; empty Rooms are removed                                                        |
| `SIGNAL_FRAME_BYTES`            |       32768 |   65536 | Inbound frame and assembled message                                                        |
| `SIGNAL_METADATA_BYTES`         |        1024 |    4096 | Join metadata                                                                              |
| `SIGNAL_PAYLOAD_BYTES`          |       16384 |   65536 | Send payload; still subject to the message limit                                           |
| `SIGNAL_QUEUE_BYTES`            |      262144 | 1048576 | Outbound queue and its in-flight queued event per socket; also capped at 64 waiting events |
| `SIGNAL_SENDS_PER_SECOND`       |          32 |    1024 | Joined text messages per socket, including invalid requests; fixed one-second windows      |
| `SIGNAL_JOIN_MS`                |        5000 |  120000 | Time from upgrade to join                                                                  |
| `SIGNAL_HEARTBEAT_MS`           |       15000 |  120000 | Ping interval, Pong deadline, and timeout per write                                        |
