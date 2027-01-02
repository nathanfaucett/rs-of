# 10: Explain the intermittent direct sync failures

Status: ready-for-agent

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

### Causes

The CI job failed again on the same commit, in a third test: "cancels an obsolete open on room loss" counted two connections. A loop of connections between two fresh pages showed these faults in the handshake of `peer-transport.ts`. All are older than this branch.

- **Lost first message** (15 of 2,600 connections), fixed: the responder sent its proof when its channel opened. Chromium sometimes loses a message that arrives while the opener's channel opens. The opener then read "ready" as the proof and closed a good connection. The responder now answers the opener's proof.
- **Proof before the answer is applied** (1 of 8,000), fixed: the opener's channel opened before the browser reported the remote description, so the proof had no fingerprint. Proofs now wait for it.
- **Dead channel** (about 1 in 5,000), not fixed: Chromium opens the responder's channel, then reports it as "connecting" and never opens it again. The attempt fails at once, and the session tries again. Waiting for the channel does not help.

`peer.pw.mjs` has a test for each fix. Both tests failed before their fix.

Open: a lost connection explains the missing and the second connection. It was not shown to cause the store that stayed on "syncing".
