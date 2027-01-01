# 10: Explain two intermittent direct sync failures

Status: needs-triage

Work status: open

Blocked by: none

Spec: [One way to handle devices](../spec.md)

## What to build

A store never stays on "syncing" after its exchange failed, and a failed connection in the browser tests says why.

## Acceptance checks

- [ ] The cause of each failure below is known, and is fixed in the product or in the test.
- [ ] The `attempt` fixture in `peer.pw.mjs` reports the error of a connection that fails. Today it turns every error into `false`, and most tests do not check the result.

## Current evidence

Both tests failed once, in the same CI run, on `b2ac15825` (job 164638076475):

- `device-sync.test.ts`, "SQL and file failures are separate, and local edits continue": the `records` store stayed on "syncing" for 40 seconds. Expected "error". `device-sync.ts` reports a result only when no exchange is running, so an exchange that never settles could cause this. This is not confirmed.
- `peer.pw.mjs`, "SQL rejects a received batch after removal and re-add before apply": `conn is not defined`, because the connection was refused or closed within 616 ms.

Not reproduced: 30 repeats of each test pass on the same commit, and 30 more with the CPU limited to 120%. Both tests passed in the 12 earlier CI runs that finished this job. The branch changes no code that they use.

## Comments
