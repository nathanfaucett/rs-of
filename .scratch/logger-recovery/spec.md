Status: ready-for-agent

# Logger deletion and Room restart recovery

## Outcome

Finish the safety requirements of the Logger history interaction work. A failed or interrupted operation must not silently lose its recovery information or report that an uncommitted operation succeeded.

This specification expands the history interaction specification to permit changes to Logger persistence, synchronization coordination, and their owning interfaces where necessary. It does not change OpenAPI. It does not promise secure erasure or immediate erasure of copies on other Devices.

## Attachment deletion

Deleting an Entry or Log, or removing an Attachment while editing an Entry, must preserve a durable deletion intent until the image deletion can be completed. Commit the record changes and the relevant intents atomically. Before that commit, a failure leaves the original records and Attachment references intact. After commit, the record change is complete; a later cleanup failure must not be reported as if the record still exists. Retry incomplete cleanup after restart and synchronization without deleting a live Attachment.

Attachment identity and path are immutable and must not be reused. Removal wins over a concurrent edit or reference to that same Attachment: the removed Attachment must not remain live. Preserve other concurrent Entry edits and unrelated Attachments; do not overwrite the whole Entry with a stale version to remove a reference. Entry deletion and Log deletion remain deletions, not edits to preserve. Account for independent SQL and File System delivery, absent image content, repeated delivery, concurrent offline changes, and interruption at each persistence boundary. Do not acknowledge an absent path as deleted unless a durable deletion marker prevents later delivery from restoring it. Keep deletion evidence until safe retirement is proven. If a guarantee is not supported by the File System owner, extend that owner rather than silently suppressing the failure.

The current Entry values are stored as one SQL JSON value. SQL's canonical conflict selection does not by itself preserve independent concurrent edits within that value. A complete implementation must provide a merge representation or conflict resolution that preserves those edits; filtering the visible value after selection is not sufficient. A File System retirement marker may arrive before its SQL intent, so the UI must handle temporarily unavailable content without claiming the record was already removed.

Log deletion is not recoverable in the UI after its record transaction commits. Its confirmation must state that it removes the Log, Entries, Summaries, and images and cannot be undone. Cleanup may continue after the Log disappears; expose an actionable pending or failure state rather than claiming that pending cleanup is complete.

## Room restart

Cancel changes nothing. Generate the new code before changing the durable binding. The Room transition must have one durable, atomic commit point: before it, failure preserves the old binding; after it, the new binding and code remain available and recovery completes without creating another Room. Do not report a post-commit repair failure as a failed transition that retained the old Room.

Reconcile derived settings and runtime state on restart. Prevent concurrent tabs and settings changes from restoring a stale binding or exchanging Logger data through a stale Room after the declared transition boundary. Define and test how in-flight exchanges stop. Keep local Logs and images. Restart leaves the old Room; it does not claim to revoke profile-wide Device approvals or erase remote data.

## Validation seams

- Exercise record operations through the Logger store and real browser storage, including injected failures, reload, retry, and unrelated Attachments.
- Exercise Room transitions through the Logger application and real browser profiles, including concurrent tabs, interrupted transitions, retry, and old/new Room exchange.
- Exercise independent SQL and File System delivery with two profiles, including a late image and a concurrent edit/delete.
- Retain the desktop and 390 px Logger history browser checks. Test cancel and keyboard behavior through accessible controls.

## Acceptance

- A pre-commit deletion failure leaves the record and its images usable; a post-commit interruption leaves durable cleanup work that resumes.
- Cleanup errors are observable and retryable, not silently treated as success. A delayed image cannot reappear as live content after its deletion is committed.
- A pre-commit restart failure retains the old binding; a post-commit failure retains the new binding and code and resumes reconciliation after reload.
- Concurrent tabs cannot commit conflicting Room transitions or restore a stale setting. Tested synchronization does not exchange data through the old Room after the stated transition boundary.
- Confirmation text accurately describes irreversible Log deletion and Room restart.
- Focused failure and interruption tests, Logger browser tests, and relevant real-owner sync tests pass. Document any unsupported platform or synchronization limits.

## Compatibility

Logger is unreleased. Change its persisted model and internal APIs directly; do not add migration shims or parallel legacy implementations. Record the impact on existing local data before changing its format. Do not delete user data to make a test pass.
