# Redis-compatible KV subset

KV protocol handlers. See [db/kv](../kv/README.md) for the consumer.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p ofdb-kv-server --test transaction
```

The test checks that rollback and stream closure discard writes.

## Reference

Run the standalone KV server in RESP2 mode on a trusted host. Install Redis CLI and use two terminals. From the repository root, start the server with a disposable data file.

```sh
kv_demo_dir="$(mktemp -d)"
cargo run --locked -p ofdb-kv-server-cli -- --database "$kv_demo_dir/kv.redb" --address 127.0.0.1:16379 --redis
```

From the second terminal, set and read a key.

```sh
redis-cli -h 127.0.0.1 -p 16379 SET greeting hello
redis-cli -h 127.0.0.1 -p 16379 GET greeting
```

The commands print `OK` and `hello`. Stop the server with Ctrl+C, then remove the disposable directory.

The listener accepts plaintext TCP on loopback only. All local clients can access
the selected redb database. The CLI selects one protocol per process. Keep the
database file in one process at a time. The adapter uses the existing KV value,
expiry, generation, tombstone, and history formats. Existing KV files require no
conversion.

| Command                                       | Behavior                                                                                                                   |
| --------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------- |
| `PING [message]`                              | Returns PONG or the message.                                                                                               |
| `GET key`                                     | Returns Blob or UTF-8 Text bytes. Missing and expired keys return null. Other KV values return `WRONGTYPE`.                |
| `SET key value [EX seconds\|PX milliseconds]` | Stores binary-safe Blob bytes. Replaces the entire value and clears any previous expiry unless an expiry is supplied.      |
| `DEL key [key ...]`                           | Tombstones visible keys of any type and returns their count. Missing, expired, and duplicate keys do not add to the count. |
| `SCAN 0`                                      | Returns cursor `0` and all visible UTF-8 keys in key order if the scan fits its budget.                                    |
| `MULTI`, `EXEC`, `DISCARD`                    | Queues supported commands, executes them in one KV transaction, or discards the queue.                                     |

The server applies expiry through the KV clock at the start of each command or
batch. Expiry hides data without a tombstone. Explicit deletion and recreation
use the KV generation rules.

Command and argument errors during queueing cause `EXECABORT`. A command reply
such as `WRONGTYPE` can appear in an otherwise committed EXEC array. A storage
failure during execution rolls back the batch. Storage errors have the form
`KVERR <KV error kind> storage operation failed`. A commit error or a lost reply
can leave the commit outcome unknown. Disconnect discards an unexecuted queue.

## Limits

- 32 concurrent connections, 4,096 requests per connection, and 30 seconds to
  read a request or write a response. At capacity the server closes new sockets.
- Flat RESP2 arrays of 1 to 16 bulk strings. Up to 68 KiB per request, 64 KiB
  per argument or GET value, and 1 KiB per UTF-8 key. Invalid or oversized frames
  cause an error and close the connection.
- Eight commands per transaction. Relative expiry must be positive and at most
  30 days. Each execution admits at most 1,024 native read entries and 8 MiB of
  encoded native reads. These budgets do not cap decompression, CPU time, or
  process memory.
- SCAN supports one complete pass of at most 128 KV generations, including
  tombstones and expired generations. If the scan exceeds a limit it returns an
  error. SCAN patterns, count hints, and continuation cursors are unavailable.

Other commands and options return an error. The subset excludes RESP3 negotiation,
authentication, database selection, WATCH, Lua, clustering, eviction, Redis
replication, and collection operations.

Run the TCP acceptance test with a Redis CLI available on the test host.

```sh
OF_TEST_REDIS_CLI=redis-cli cargo test -p ofdb-kv-server-cli --test redis -- --ignored
```

## Docker

The `ofdb-kv-server` Docker image (target `ofdb-kv-server` in the root `Dockerfile`) builds `kv-server-cli` with the `redb` and `server` features enabled. It exposes the database on port `8080` and accepts the `--redis` flag to serve the RESP2 subset.

Because `serve_redis` binds to loopback only, the container must use **host networking** (`--network host`) so that clients on the same machine can reach `127.0.0.1:6379`.

```sh
docker run --rm --network host \
  -v kv-data:/app/data \
  ghcr.io/nathanfaucett/rs-of/ofdb-kv-server:main \
  --database /app/data/ofdb.redb \
  --address 127.0.0.1:6379 \
  --redis
```

Or with docker compose (host networking):

```yaml
services:
  kv-redis:
    image: ghcr.io/nathanfaucett/rs-of/ofdb-kv-server:main
    build:
      context: .
      dockerfile: Dockerfile
      target: ofdb-kv-server
    network_mode: host
    environment:
      OFDB_DATA: /app/data/ofdb.redb
    volumes:
      - kv-data:/app/data
    command:
      - --database
      - /app/data/ofdb.redb
      - --address
      - 127.0.0.1:6379
      - --redis
```

Clients on the host can then use any Redis client:

```sh
redis-cli -h 127.0.0.1 -p 6379 PING
redis-cli -h 127.0.0.1 -p 6379 SET greeting hello
redis-cli -h 127.0.0.1 -p 6379 GET greeting
```

### Limitations

- No handshake commands (`HELLO`, `AUTH`, `SELECT`, `CLIENT SETINFO`) are supported; configure your client to skip them.
- No pubsub, blocking ops, WATCH, Lua, or server info.
- 64 KiB values, 1 KiB UTF-8 keys, 16 args, 8 commands per transaction.
- Expiry, SCAN patterns, and COUNT hints are unsupported.

The subset excludes RESP3 negotiation, authentication, database selection, WATCH, Lua, clustering, eviction, Redis replication, and collection operations.
