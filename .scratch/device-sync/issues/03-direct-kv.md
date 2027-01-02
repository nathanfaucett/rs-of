# 03: Sync a local KV database between paired apps

Status: ready-for-agent

Work status: blocked

Blocked by: [02 Keep reachable devices syncing and report failures per peer](02-peer-recovery.md)

Spec: [Independent Device Sync and Server Sync](../spec.md)

## What to build

Add named KV stores to Device Sync. Reuse the bounded KV history exchange, Device Group checks and peer scheduling. Keep signed-in KV attachment with Storage-backed services 05.

## Acceptance checks

- [ ] Use a tested SDK guide example to pair two profiles and exchange puts, updates and deletes without an account or Storage.
- [ ] Edit the same and different keys offline. Reconnect in both orders, reopen the stores and verify identical state under existing KV conflict and deletion rules.
- [ ] Exercise multiple pages and a value larger than one frame. Interrupt and resume within existing protocol limits. Report unsupported sizes explicitly. Repeating an exchange leaves state unchanged.
- [ ] Reject unrelated apps, Rooms, store names and removed members. A failed KV exchange leaves SQL, files and local edits usable. Include KV in per-peer status and cancellation tests.

## Current evidence and limits

The browser Device Sync store list accepts SQL and files only. Verify the browser KV binding supports bounded exchange before adding any missing adapter.

## Comments
