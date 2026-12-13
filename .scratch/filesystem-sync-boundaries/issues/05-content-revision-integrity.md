# 05: Bind content integrity to Content Revisions

**What to build:** Record a content digest with every new Content Revision and verify fetched bytes against that digest before publication. Local writes compute the digest over the exact staged bytes on native and browser stores. A provider that returns truncated, corrupted, or substituted content for otherwise valid metadata is rejected instead of having those bytes retained. This is an integrity check between File Entry metadata and content, not a signature or a defense against an author who maliciously changes both.

**Blocked by:** 02 — Replace metadata gossip with checked incremental sync; 03 — Validate imported File Entry metadata and peer identity.

**Status:** ready-for-agent

- [ ] File Entry metadata carries a digest for every newly created Content Revision, using one documented algorithm and encoding across native and browser Replicas.
- [ ] Create, full write, offset write, append, truncate, and rename compute or preserve the digest for the exact staged bytes before metadata commit.
- [ ] Fetch and upload publication verify the complete streamed content against the expected digest before making it locally visible or committing staged content.
- [ ] A digest mismatch returns an explicit integrity error, preserves the prior visible revision, and cleans the staged bytes; earlier valid content remains readable.
- [ ] Correct empty, single-chunk, multi-chunk, truncated, appended, and renamed content verifies successfully with the same external behavior as before, apart from the added integrity check.
- [ ] Metadata validation covers the digest field, and browser-authored revisions verify on native Replicas as well as native-authored revisions in browsers.
- [ ] Documentation states the trust limit: the digest detects metadata/content inconsistency and corruption, but does not authenticate an authorized metadata author or replace application encryption.
- [ ] The unreleased schema/protocol break is recorded without migrations or a legacy non-digest path.
- [ ] Focused native and browser filesystem tests, storage-server transfer tests, curated Rust checks, and affected TypeScript checks are run, with limits recorded.

**Current evidence:** Content Revisions are currently fresh UUIDs and content is addressed only by file and revision identifiers. Fetch streams provider bytes into staged storage without a digest or expected-length check. The database histories already have content-hashed Automerge changes, but filesystem content has no equivalent integrity binding.
