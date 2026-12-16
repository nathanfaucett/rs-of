# 04: Signaling username and password

**Status:** ready-for-agent
**Work status:** resolved

**Blocked by:** None

The signaling server can require HTTP Basic auth. The settings form has a base URL field plus separate optional Username and Password fields. The app composes them into the stored URL and percent-encodes the values. Both fields are filled or neither. Credentials typed into the URL field itself are an error.

## Acceptance

- [x] Username and password are accepted, stored composed, and split back on load.
- [x] A URL with embedded credentials is rejected by the parser and split by the UI for repair.
- [x] The password field is masked.

## Comments

Resolved. `splitSignalingUrl` and `composeSignalingUrl` in `packages/ui/src/lib/device-sync.ts` move between the stored composed form and the two display fields. The composition requires both values or neither, rejects a path, query, or fragment, and rejects insecure schemes. `parseSignalingUrl` in `packages/signaling-client/src/room.ts` validates that credentials are encoded and paired.

Verified by `device-sync.test.ts` (ui, 24 tests) and `room.test.ts`.
