# Logger sync status

Status: ready-for-agent

## Problem Statement

Logger displays cloud status from its SQL attachment. The separate filesystem attachment can fail or still be transferring images while the app shows **Synced**.

## Solution

Show one cloud status for records and images. Show **Synced** only after both required attachments report success for the current sign-in and neither reports newer pending work or an error. If image sync fails, use the existing status surface to tell the User that images still need sync. Local editing stays available.

## User Stories

1. As a Logger User, I want one status, so that I can tell whether my records and images finished syncing.
2. As a Logger User, I want to know which part needs attention, so that I can keep using the app while sync recovers.
3. As an application developer, I want to use the SDK's attachment status, so that my app does not need to inspect transport messages or file receipts.

## Implementation Decisions

- Logger owns the combination because Logger knows which attachments its data requires. Reuse the existing SQL and filesystem status callbacks and the shared status control. Label setup failures as well as transfer failures.
- Reset both inputs when the account or sync mode changes. Ignore callbacks from retired attachments. Keep view refresh separate from completion status.
- Keep direct sync controls and cloud sign-in in their existing locations. Explain that a completed round describes recorded sync progress. Use the backup procedure for recovery from loss.
- No public API, wire, or persisted format change is required.

## Testing Decisions

- Extend the existing Logger browser test against a real Node. Let records arrive while image transfer is delayed or interrupted. Verify that the status stays pending or reports an image error. Complete the transfer and verify that the image opens and the status changes to **Synced**.
- Use existing application tests for attachment failure, sign-out during transfer, and account replacement. If the shared control changes, check the Password Manager status in the browser too.

## Out of Scope

Atomic publication across Resources, a new status dashboard, and backup.

## Further Notes

Advances [M4](../../docs/goal.md#m4--additional-resource-and-client-support). This spec can ship with the current transfer protocol. The [filesystem efficiency spec](../filesystem-sync-efficiency/spec.md) and [browser freshness spec](../browser-sync-freshness/spec.md) reuse this status contract.
