Status: ready-for-agent
Work status: resolved

# 06 — Sign-in and Storage sync from the extension

## User outcome

I sign in to my Sync Server from the extension. My encrypted vault history uploads and
restores, my offline edits merge after I reconnect, and I see the sync status.

## Scope

- Add the sign-in flow to the extension: a full-page tab of the application, or the external
  authorization flow of the browser. The callback must land on an extension page. The worker
  holds the session after the callback.
- Attach each vault and the User identity store to Storage through the existing browser SDK
  facade, exactly as the web application does. No second sync model and no second identity
  model.
- Wake sync on worker events: a local commit, an alarm wake, a message, and a browser start.
  A service worker has no page focus event, so focus-driven wake behavior does not apply
  here.
- Keep the direct device sync Rooms unchanged. The durable one-Room-per-vault binding and
  the peer identity store already work in a browser origin.
- Show the sync status and the sync errors in the popup, with the same notice policy as the
  full application.

## Non-goals

- No polling and no background token renewal.
- No promise of continuous remote delivery, durable replay, or immediate two-Device
  convergence.
- No change to the IdP, Storage, Management, or Device HTTP contracts.
- No claim of qualified production synchronization.

## Acceptance checks

- The real-backend seam proves on local Chromium with a real local composition: sign-in from
  the extension, an encrypted first upload, a restore in a clean extension profile, an
  offline edit that merges after reconnect, and a sign-out that stops exchange. The test
  reads only ciphertext and checks that raw test secrets and the master password stay out of
  server persistence.
- The extension acceptance suite passes for the sign-in surface reachability.
- The existing synchronized acceptance suites stay green.

## Dependencies

- 01 (worker session). The sync attachments need an owner that survives popup closes.

## Current evidence or qualification limits

- The current real-backend qualification covers the web application surface. This issue
  extends it to the extension surface, and only the tested Chromium workflow is qualified.
- A worker sleep can pause exchange. The documentation must state that sync continues when
  the worker wakes, and must not promise continuous delivery.
