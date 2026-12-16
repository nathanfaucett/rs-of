# 05: Signaling base URL only

**Status:** ready-for-agent
**Work status:** resolved

**Blocked by:** None

The signaling field holds the server base URL. The client package appends the well-known WebSocket path (`/v1/ws`). A path, query, or fragment in the field is an error. The unified server serves signaling at the root, not under `/signaling`.

## Acceptance

- [x] A base URL with an empty or `/` path parses and appends `/v1/ws`.
- [x] A URL with a path, query, or fragment is rejected.
- [x] The unified server serves the signaling socket at `{origin}/v1/ws`.

## Comments

Resolved. `parseSignalingBaseUrl` in `packages/signaling-client/src/room.ts` accepts an empty or `/` path only. `services/unified-server/src/first_run.rs` and `tests/support/seeded_fixture.rs` merge the signaling router at the root. The composition test connects to `/v1/ws`.

Qualification limits:

- The unified-server composition tests need serial execution (`-- --test-threads=1`). Parallel runs exceed the 3-second startup budget, on the base commit too.
- The password-manager composition flag was stale (`--password-manager-origin`); it is now `--app-origin`.

Verified by `room.test.ts`, the SDK browser tests, and the unified-server composition tests (9, serial).
