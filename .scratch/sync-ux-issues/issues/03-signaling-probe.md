# 03: Probe the signaling server before trusting it

**Status:** ready-for-agent
**Work status:** resolved

**Blocked by:** None

A saved signaling URL must be checked before the app trusts it for pairing or sync. The check joins a one-off Room with a random ID and leaves at once. A failed check reports the reason and saves nothing.

## Acceptance

- [x] A reachable server passes the check and the URL is saved.
- [x] An unreachable or wrong URL fails the check with a readable message and saves nothing.

## Comments

Resolved. `checkSignalingUrl` in `packages/signaling-client/src/room.ts` joins one throwaway Room. The UI probes before save and shows `Could not save signaling URL. <detail>` on failure.

Note: a Node-side probe cannot send HTTP Basic auth from URL userinfo, so a credentials URL fails from Node. The browser path sends it, and the check runs in the browser.

Verified by `room.test.ts` (signaling-client, 8 tests) and the SDK browser tests (29 tests, against a real signaling server).
