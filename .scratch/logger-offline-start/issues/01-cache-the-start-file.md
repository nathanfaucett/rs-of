# 01: Cache the file that starts Logger

Status: ready-for-agent

Work status: open

Blocked by: None

Spec: [Start Logger offline every time](../spec.md)

## What to build

After offline setup, a User can open Logger without a network, also when the browser's HTTP cache is empty.

## Acceptance checks

- [ ] A browser test on the static build output fails before the fix and passes after it. It does not depend on the HTTP cache.
- [ ] Each top-level Logger route opens and reloads offline, at the root and under a base path.
- [ ] If `app/env.js` is missing from the worker cache, Logger shows "Offline assets missing" and not "Ready for offline use".
- [ ] A damaged offline copy still gives the existing recovery message. The worker does not mix deployments.
- [ ] The Logger offline suite and the Pages shared-origin suite pass.

## Scope and evidence

Password Manager has the same fix and tests. Reuse its offline route checks if they fit both apps. Do not change the update policy. See the evidence in the spec.

## Comments
