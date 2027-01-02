# 01: Run both sync paths on the same local stores

Status: ready-for-agent

Work status: open

Blocked by: none

Spec: [Independent Device Sync and Server Sync](../spec.md)

## What to build

Let an SDK app start, retry and stop either path independently. Use the existing SQL and File System interfaces and show all four configurations in the tested app guide. Keep workspace selection and consent with the app. Leave the Logger cutover to 04.

## Acceptance checks

- [ ] Run local only, direct only, server only and both against the same persistent stores without copying or reopening data to change modes.
- [ ] With no account, pair and exchange edits. With no Room, sync through Storage. A failed Room settings read cannot block authorized Storage work. A failed sign-in cannot stop direct exchange.
- [ ] Stop or restart either path during a transfer. The other path still transfers new edits. Closing one attachment leaves the app’s handles usable.
- [ ] Change the selected workspace in two tabs during an exchange. Drain or cancel old work before rebinding. No stale callback publishes into the new workspace.
- [ ] Test with the SDK browser fixture and a local Installation. Keep existing app builds working until 04 removes obsolete lifecycle hooks.

## Current evidence and limits

Logger currently starts Storage from the unpaired callback. Password Manager already runs both paths. The SDK exposes separate entry points. Preserve them where sufficient.

## Comments
