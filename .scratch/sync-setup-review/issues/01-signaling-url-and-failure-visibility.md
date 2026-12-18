Status: needs-triage
Work status: resolved — implemented on branch `better-sync-ux`

# 01 Empty signaling suggestion and a reported signaling failure

## User outcome

A production build that names no Node offers no local Portless address, and a
signaling server that does not answer is named as the problem instead of a Room
that connects forever.

## Implementation

- `packages/ui/src/lib/device-sync.ts`: `unifiedSignalingUrl(origin)` returns an
  empty string when the build configures no origin. The portless default is
  gone; the person enters their own signaling server.
- `apps/password-manager/src/lib/devices/DeviceSettings.svelte`: passes the
  build-time configured origin (`env["PUBLIC_UNIFIED_ORIGIN"]`) like Logger,
  instead of the resolved Node origin that carried the portless fallback.
- `packages/sdk/src/peer-session.ts`: `DirectSyncStatus` carries `signaling`
  (`connecting` or `unreachable`). The first failed Room join reports
  `unreachable` at once; the session keeps retrying with backoff and returns to
  `connecting` after a successful join.
- Both applications map that state to a new `signaling` status, and
  `packages/ui` adds one copy line plus the alert icon path in `SyncStatus`.
- `packages/ui/src/lib/DeviceSettings.svelte`: pairing proves the signaling
  server answers before it opens a Room, and the save and pairing failures use
  one message that names the signaling server.

## Scope and non-goals

- Scope: the direct-sync session, the Devices card, and the shared sync status.
- Non-goals: the presence preview (`watchPeerPresence`) keeps its existing
  "unknown" hint. `node-origin.ts` and the management app keep their own Node URL
  defaults; the sign-in path is outside this review.

## Acceptance checks

- `pnpm --filter @ofsdk/ui run test`, `run check`, and `run lint`
- `pnpm --filter @ofsdk/sdk run check` and the unit suite
- `pnpm --filter @ofsdk/password-manager run check` and `run test`
- `pnpm --filter @ofsdk/logger run check` and `run test`

## Dependencies

- `pnpm packages:prepare` builds the workspace packages the checks resolve.

## Current evidence or qualification limits

- New unit tests cover the empty suggestion and the unreachable join.
- A new browser test in `packages/sdk/browser-tests/session-manager.test.ts`
  reports `unreachable` with no server.
- Two pre-existing browser failures reproduce without this change in this
  environment: `runs at most one attempt per approved peer` and the oversized
  frame rejection in `peer.pw.mjs`. They fail the same way on the parent commit.
