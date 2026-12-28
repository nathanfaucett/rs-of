# Reliable local data and sync

Status: ready-for-agent

Milestones: [Single-Node encrypted synchronization](../../docs/goal.md#m2--single-node-encrypted-synchronization), [Two-Device offline use](../../docs/goal.md#m3--two-device-offline-use-and-administration), and [Additional resource support](../../docs/goal.md#m4--additional-resource-and-client-support)

## Problem Statement

Logger and Password Manager can work offline, but users can still face stale views, ambiguous save results, and sync failures after data grows. Logger can lose the work needed to finish removing an image. Direct sync can report success while image bytes are still missing. Developers also face inconsistent instructions for notifications, attachment lifetime, and protocol receipts.

## Solution

Make local reads and writes predictable as data grows. Recover interrupted image removals and unconfirmed saves. Show what is ready offline. Keep the developer contracts tested through the same entry points the apps use.

## User Stories

1. As a Logger user, I want a removed image to stay removed after a restart or after an older Replica reconnects.
2. As a Logger user, I want to read records while images arrive and know which images I can open offline.
3. As a Logger user, I want to continue editing records when another tab owns the image root and recover image access when it becomes free.
4. As a user with two tabs or an extension worker, I want a committed local edit to appear after I return to an open view.
5. As a user switching accounts, Rooms, or vaults, I want old refreshes and sync results to leave my active workspace and lock state alone.
6. As a user, I want an interrupted save checked before I retry it or lose my draft.
7. As a user with years of data, I want small local edits to stay responsive and retained history to sync when I reconnect.
8. As a developer, I want to know how to open a local store, read changes, bind a Resource, attach sync after consent, and stop it safely.
9. As a developer, I want the docs and declarations to match the behavior of the package I build or install.

## Implementation Decisions

### Logger image lifecycle

- Keep SQL removal intents until the File System durably retires the immutable path. Hide the removed image when its SQL removal commits. Retry work in the same workspace after interruption at either store. Handle paths whose bytes never arrived and paths already retired.
- Use the existing Logger status and image placeholder. For signed-in and direct sync, combine the active record and image outcomes. Complete only after both finish. Use the current image revision to distinguish local content, pending bytes, a blocked root, and a read failure. Keep readable content available offline. Ignore retired callbacks and show pending removal work until it completes.

### Browser SQL cost and sync capacity

- Measure Chromium open, one selective read and edit, Logger history display, Password Manager unlock, and clean-profile restore as retained history grows. Capture read count and bytes, latency, and memory where measurable. Reuse the revision-checked IndexedDB point and page primitives where they fit. Preserve atomic rows, catalog, indexes, and history, including across caller awaits and concurrent writes. Use the measurements to remove repeated Logger history reads.
- Fix the broad SQL manifest's single-frame ceiling in SQL history. Keep frame and cumulative intake limits, selected discovery, canonical identities and Tombstones, admission checks, and valid progress from earlier committed batches. An incomplete manifest cannot start apply. Preserve staged restore and publication receipt recovery. Keep over-limit errors actionable and local writes usable.

### Browser context and write recovery

- Wake SQL readers after a durable local change in the same store across tabs and workers. Reread the persisted revision on notification and resume. Keep notifications free of record payloads and secrets. Preserve vault lock and workspace boundaries. Keep one File System root owner and let users recover after admitted work settles and the root becomes free. Use existing extension wake events.
- Expose an unknown commit result where the caller cannot prove the durable outcome. Keep SQL's existing error contract and make KV's post-issue deadline behavior explicit. Preserve commit observation through completion. Apps must verify the expected record or revision and retain the draft when the outcome remains uncertain. Reuse the intended identity for a create. Keep Logger image bytes that a pending SQL commit could reference. Do not replay an unconfirmed write automatically.

### Developer contracts and compatibility

- Reuse SDK session lifetime, cancellation, and error handling where the SQL and File System adapters have the same needs. Explain local open, change observation, consent, Resource bindings, status, awaitable detach, and handle close. Keep policy and app validation with the app. Keep permission and native Selection checks with Storage.
- Update docs and public declarations with each change. Correct SQL history version text, the KV notification payload description, and the File System metadata checkpoint and content receipt rules. Compile examples against built or packed public surfaces. Cover local KV, caller-owned exchange, Storage catalog access, and native replication.
- Preserve persisted layouts and history. If SQL manifest framing changes the wire format, bump its version and update affected WASM, Storage, direct, and native consumers together. Reject earlier wire versions. Keep existing public entry points where practical and update callers together when a contract must change.

## Testing Decisions

- Use Logger's offline, signed-in, and direct Chromium flows for failed and resumed image removal, stale Replica delivery, partial image restore, local read errors, and account or Room switches. Run at least one interruption through both actual stores.
- Compare a selective SQL read and edit with at least ten times the unrelated data. Assert bounded read work, atomic commits, rollback, and revision checks. Record app timing and memory evidence separately from deterministic assertions.
- Exchange a fixture whose old manifest exceeded 1 MiB but whose new session fits its cumulative budget. Verify convergence, unchanged work, interruption and retry, and rejection of malformed or over-budget input. Exercise the public browser, real Storage, and native history paths that use the framing.
- Exercise two offline tabs, a competing File System root owner, and the unpacked Password Manager extension. Check lock, account isolation, and missed wakeup recovery. Force a write result to be lost after issue. Verify durable state before retry and check for duplicate records, lost images, or discarded drafts.
- Build the affected packages and check generated contracts. Use public SDK and app flows to verify attachment teardown, session replacement, late callbacks, and the documented status and error behavior. Record actual qualification by browser, transport, and workload.

## Out of Scope

- Managed browser KV attachments, npm publication, or a universal persistence facade.
- Generic transactions across stores, multi-owner File System roots, automatic history compaction, or durable notification replay.
- New authorization or Selection behavior, remote erasure, or broader platform support claims without tests.

## Further Notes

- The five implementation tickets each deliver a testable path and can start independently. Contract changes and example checks belong in the ticket that changes the behavior.
- The review established the source behavior. It did not run the suites or qualify new browser or workload limits.
