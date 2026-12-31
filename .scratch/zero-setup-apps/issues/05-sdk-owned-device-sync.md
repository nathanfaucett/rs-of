# 05. Move device sync into the SDK

Status: ready-for-agent

Work status: resolved

Blocked by: [02. Keep local settings in one KV database](02-one-local-settings-store.md)

Spec: [Apps that sync without a server to run](../spec.md)

## Outcome

A developer adds device sync by handing the SDK their stores. They write no Room, transport, locking, or retry code.

## Scope

Add one SDK entry point. This shows the intended size, not the final API:

```ts
const sync = await app.syncDevices({
  sql: [{ database, records, validate }],
  files: [{ fileSystem }],
});
sync.watch(showStatus);
```

The SDK keeps using WebRTC and the signaling server.

**The SDK owns** pairing state, approvals, the saved Room binding, connections, retries, tab coordination, shutdown, and one status that covers all attached stores.

**The app owns** which stores to sync, history records, validation, consent text, and refreshing its views.

- Password Manager still syncs one chosen vault and may send its encrypted identity record to a new device. Provide a small hook for that first exchange.
- Logger still syncs records and images together. Choosing device sync still stops its Storage exchange first.
- Move both apps and delete their direct sync code and duplicate binding modules.
- Add a short guide: create an app with SQL, KV, and files, then turn on device sync.

Non-goal: moving sign-in, vault sharing, or account workspace rules into the SDK.

## Acceptance

- [x] Neither app imports peer store, transport, session, or Room functions.
- [x] A test app outside both products syncs a SQL table and a file using only the guide.
- [x] With several tabs open, changing or turning off sync leaves no exchange running on the old binding.
- [x] A SQL failure and a file failure are reported separately, and local edits remain.
- [x] Record the lines removed from both apps.
- [ ] Both apps' device and sync suites pass.

## Comments

Entry point: `createOfflineApp({ id }).syncDevices(...)`. The guide is `packages/sdk/offline-app.md`; a test requires its code to match the tested app.

Both apps' source, without tests, changes by 480 added and 1,375 removed lines.

Suites run on a slow four-core machine. These tests fail there and also fail the same way on commit `15efa756`:

- SDK: "direct filesystem sync converges after sustained offline edits".
- Logger sync: "restores a photo after the source browser closes", "many small files" (68 and 67 token requests, not 66), and "selects incremental revisions".
- Password Manager extension: "a trusted same-document submit", "a save offer follows only a prompt same-origin form redirect", and the extension sync test.
- Logger offline and history tests that exceed their default time limits.

The vault sharing test passed once in five runs. Its failures include dev proxy 502 responses and waits that also fail on that commit. One failure was a real race: a member refresh could remove the "Revoked" state. That is fixed and has a unit test.
