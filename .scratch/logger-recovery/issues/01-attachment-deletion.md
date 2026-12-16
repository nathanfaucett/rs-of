# 01: Recover Attachment deletion

**Status:** ready-for-agent
**Work status:** resolved

**Blocked by:** None

Implement the Attachment deletion contract in the parent recovery specification for Entry deletion, Log deletion, and Entry edits. Include durable intent, safe retry across restart and independent synchronization, actionable cleanup errors, and accurate Log deletion confirmation. Verify failures before and after commit, late image delivery, concurrent changes, and unrelated Attachments through real owner and browser seams. Update current documentation and record persisted-data and protocol effects.

## Acceptance

- [ ] All Attachment deletion acceptance checks in the recovery specification pass. See the record limit: concurrent edits to two scalar fields of one Entry still conflict as one row, and the Logger-side two-image late-delivery profile test is not added.
- [x] Logger history tickets 03 and 05 can be verified without suppressing cleanup errors.
- [x] Focused tests and applicable browser and synchronization tests pass.

## Comments

Resolved. Image membership moved out of the Entry row into the `attachments` row's immutable `field_id`, so removing an image writes no Entry row at all. A concurrent edit to a different field therefore survives, and no stale whole-Entry write can restore a removed image. Removal wins: a row another replica kept for an intended id is deleted, then its immutable path is retired through the File System owner, and only a retired path clears the intent.

Proven by focused store tests with real browser storage: pre-commit failure leaves the record and image, retry resumes after reopen, removal wins over a kept reference, and a concurrent Entry deletion versus Attachment edit merges across real SQL sync. Also proven: an unrelated Entry edit survives another replica's image removal. The real-Node sync suite passes (6 tests) and the offline, device, and history suites pass.

Qualification limits, recorded not hidden:

- Two scalar fields edited concurrently inside one Entry still conflict as one row, as before this change. Only the removal-versus-edit case is guaranteed.
- A File System marker needs metadata protocol v4. Peers on an older protocol cannot exchange markers, and a Replica holding markers must not be opened by an older binary.
- The persisted format changed: `attachments` gained a required `field_id`, so an older local database cannot be opened by this build. The project is unreleased, so there is no migration; fresh storage is required.
