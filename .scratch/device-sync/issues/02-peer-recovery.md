# 02: Keep reachable devices syncing and report failures per peer

Status: ready-for-agent

Work status: open

Blocked by: none

Spec: [Independent Device Sync and Server Sync](../spec.md)

## What to build

Schedule SQL and files per approved peer. Use presence to schedule work and authenticated membership to permit it. Reuse retry and cancellation utilities. Keep transport and store errors distinct. Do not change the signaling protocol.

## Acceptance checks

- [ ] With three approved profiles and the first peer offline, the other two exchange records and photos without waiting for its timeout. Absence alone produces no error. A returning peer catches up.
- [ ] Bound stalled opens and exchanges. Retry transient failures with backoff. Resume on peer return, reconnect, visible resume or new work. Permanent failures do not spin. A quiet Room generates no repeated data exchanges.
- [ ] Interrupt a file after metadata arrives. Resume missing content when available without another edit. Verify exact bytes before reporting success.
- [ ] Show waiting, syncing, success, blocked connection and actionable failure. A success for one peer or store cannot clear another failure. New edits invalidate stale success. Departure and removal clear obsolete attempts.
- [ ] Exercise a never-settling channel, simultaneous writes and removal during apply in browser tests. Assert terminal status and cancellation. Record whether the prior CI failure was reproduced.

## Current evidence and limits

The file scheduler visits all approved keys in sequence. SQL reports a store result when its running count reaches zero. [Device Groups 10](../../device-groups/issues/10-intermittent-direct-sync-tests.md) records an unresolved stuck status. Reuse its handshake tests and record the diagnosis there.

## Comments
