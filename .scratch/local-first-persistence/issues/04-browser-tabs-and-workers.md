# 04. Keep browser tabs and workers current

Status: ready-for-agent

Blocked by: None (can start immediately)

Spec: [Reliable local data and sync](../spec.md)

## What to build

Refresh local SQL views after another tab or worker commits. Keep local records usable during File System root contention and let a waiting context recover image access after the owning context settles its work and releases the root.

## Acceptance checks

- [x] In two offline tabs, a confirmed SQL commit wakes the same local store. A different store, rollback, or unchanged transaction does not trigger a refresh. Check the stored revision after subscription and resume so a missed notice does not leave the view stale. Send no records or secrets in notices.

  > The public Chromium SQL test uses two offline tabs and checks scoped wakeups, absent payloads, rollback, unchanged writes, and resume after a missed notice.

- [ ] In Logger, verify offline record refresh, root contention, release after admitted work, retry, and account isolation. Keep one File System root owner and allow records to remain usable while images wait.

  > Logger exercises root contention and missed-wakeup recovery. Account isolation has focused store coverage.

- [ ] In the unpacked Password Manager extension, verify worker suspension and wake, view refresh, and vault lock. An old notification cannot open a locked vault or affect an active workspace for another account.

  > The unpacked Chromium extension resumed after a real worker stop and rejected a stale vault binding after a switch. The stale wakeup and account-switch combination still needs qualification.

- [x] Update and verify public notification and handle-lifetime examples. Correct the KV change notification contract to describe a wakeup and reread. Remove or correct fields that promise an incremental blob the stream does not provide. Keep caller-owned KV exchange distinct in the docs.

  > The KV packaging check compiles the notification example and the outcome example against the built declarations. The subscription delivers key hints for rereads. Peer exchange uses a separate caller-owned transport.

## Scope and evidence

Use scoped local SQL wakeups and existing browser lifecycle events. Preserve IndexedDB revision checks, exclusive File System ownership, and stored and wire formats. Current SQL notices stay in one WASM runtime and File System roots already use exclusive Web Locks. This ticket covers context handoff. Ticket 01 can use the existing busy state without waiting for it.
