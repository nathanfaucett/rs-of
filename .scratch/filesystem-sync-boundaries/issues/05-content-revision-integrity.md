# 05: Bind content integrity to Content Revisions

**What to build:** Record a content digest with every new Content Revision and verify fetched bytes against that digest before publication. Local writes compute the digest over the exact staged bytes on native and browser stores. A provider that returns truncated, corrupted, or substituted content for otherwise valid metadata is rejected instead of having those bytes retained. This is an integrity check between File Entry metadata and content, not a signature or a defense against an author who maliciously changes both.

**Blocked by:** 02 — Replace metadata gossip with checked incremental sync; 03 — Validate imported File Entry metadata and peer identity.

**Status:** ready-for-agent

Work status: resolved

- [x] File Entry metadata carries a digest for every newly created Content Revision, using one documented algorithm and encoding across native and browser Replicas.
- [x] Create, full write, offset write, append, truncate, and rename compute or preserve the digest for the exact staged bytes before metadata commit.
- [x] Fetch and upload publication verify the complete streamed content against the expected digest before making it locally visible or committing staged content.
- [x] A digest mismatch returns an explicit integrity error, preserves the prior visible revision, and cleans the staged bytes; earlier valid content remains readable.
- [x] Correct empty, single-chunk, multi-chunk, truncated, appended, and renamed content verifies successfully with the same external behavior as before, apart from the added integrity check.
- [x] Metadata validation covers the digest field, and browser-authored revisions verify on native Replicas as well as native-authored revisions in browsers.
- [x] Documentation states the trust limit: the digest detects metadata/content inconsistency and corruption, but does not authenticate an authorized metadata author or replace application encryption.
- [x] The unreleased schema/protocol break is recorded without migrations or a legacy non-digest path.
- [ ] Focused native and browser filesystem tests, storage-server transfer tests, curated Rust checks, and affected TypeScript checks are run, with limits recorded.

**Base evidence:** Content Revisions are currently fresh UUIDs and content is addressed only by file and revision identifiers. Fetch streams provider bytes into staged storage without a digest or expected-length check. The database histories already have content-hashed Automerge changes, but filesystem content has no equivalent integrity binding.


## Comments

- Implemented from `e73c2a30`. File Entries require a SHA-256 digest for files and `null` for directories. Local writes hash the exact stage. Fetch, including Storage upload, rejects a mismatched stage before publication and keeps earlier retained content readable. Metadata already imported remains in place and its bytes stay unavailable until a valid transfer succeeds.
- Compatibility: ordered metadata v3 and native Iroh stream v4; persisted File Entry metadata and ordered file-session frames changed. No migrations or fallback. The digest is not author authentication, application encryption, or a check on every local read.
- Red: the native public fetch test accepted truncated content on the base. Added native, Chromium, Storage WebSocket, and signed-in browser/native checks.
- Passed `cargo test -p file-system --all-targets` during implementation and the final focused integrity and ordered-frame suites (15 tests). The Storage server filesystem WebSocket and replication selection suites passed (9 tests), including a corrupt upload that closes without a receipt, leaves content unavailable, and accepts a clean retry.
- Passed the File System WASM/TypeScript build, check and lint; four filesystem Chromium tests; one SDK filesystem Chromium test on a free port; Storage client tests (43), check and lint; SDK unit tests (168 passed, four skipped) and type check; Logger type check; OpenAPI export and Storage client generation. SDK lint reports two pre-existing formatting errors in unchanged files. The default SDK browser port was occupied, so the full browser suite was not qualified.
- Passed the signed-in Logger Chromium test against a fresh native Node in both directions. The native Socket read the browser-authored bytes after upload; the browser restored the separately native-authored bytes. Updated the test fixture to follow the current setup screen order.
- Workspace limits: `just test` timed out after 220 seconds while compiling the first workspace set; the remaining curated feature sets did not run through that recipe. `just clippy` failed on existing ordered sync and test-helper lints after the new lint was fixed. `just crap` timed out during the instrumented build. No FUSE mount or non-Chromium browser run in this ticket.
