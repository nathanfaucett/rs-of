# Native Device readiness and reconnect

Status: ready-for-agent

Work status: resolved

## Problem Statement

Management can show an approved Device and a Resource Selection without knowing whether the Device has finished replication. A filesystem can exchange metadata while file bytes are absent. Existing native checks cover selected paths and some reconnect cases. They do not establish that a User can rely on a full filesystem Replica after going offline.

## Solution

Make the existing Storage view answer whether a selected Resource is available on the Device the User is checking. Use the existing Full Residency and authorized content path for offline files. Prove offline edits and reconnect through the public workflow before expanding support claims.

## User Stories

1. As a User setting up a Device, I want to see when selected data is available there, so that I can take the Device offline.
2. As a User with a partial file copy, I want to know that files still need their provider, so that I do not mistake a visible file name for offline content.
3. As a service developer, I want the native runtime to handle reconnect, so that my application can continue to use its normal local data handle.

## Implementation Decisions

- Keep Device approval, Selection, and Residency in their current owners. Use proof from the local Replica and current content rather than using policy state as a proxy. When the Node cannot verify a remote Device, show readiness as unknown.
- Distinguish a usable local copy from verified exchange completion. For Full paths, require the current bytes to be readable locally before reporting offline availability. Passthrough remains dependent on an authorized provider. Reuse the Filesystem owner path for Full materialization and connect it to the existing user flow.
- Reuse native retry, admission, history, and Tombstone delivery. Learned revocation or deselection blocks later work under current policy. A local copy that remains after revocation does not imply access or automatic erasure.
- Keep the persisted data and history wire formats. If the existing management view needs a read-only Storage readiness field, expose only evidence the responding Node can verify and update OpenAPI and its generated clients.

## Testing Decisions

- Extend the existing two-Node system process test and native Storage Selection tests. Check SQL and KV edits on disconnected Nodes, restart, and reconnect. Verify local results and the outcome of a concurrent edit or deletion.
- Start a selected filesystem with metadata and missing content. Verify that the UI reports incomplete availability. Materialize Full paths, take the provider offline, and read the bytes on the new Device. Include interrupted materialization and offline add, rename, and delete through reconnect.
- Check deselection and learned revocation with queued work. Exercise the Storage view against the composed backend for the readiness states it displays.

## Out of Scope

Continuous reporting for remote Devices, transparent multihop sync, remote erasure, and Passthrough FUSE mounts.

## Further Notes

Advances [M3](../../docs/goal.md#m3--two-device-offline-use-and-administration) and [M4](../../docs/goal.md#m4--additional-resource-and-client-support). Reuse the existing [native lifecycle qualification](../../services/storage-server/REPLICATION.md). This can proceed independently of the browser scheduler.
