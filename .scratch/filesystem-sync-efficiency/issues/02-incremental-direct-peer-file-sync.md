# 02: Incremental direct-peer file sync

**What to build:** Use the same File System change discovery for approved direct peers through the existing attachment. See the [spec](../spec.md).

**Blocked by:** [01: Incremental signed-in file sync](01-incremental-signed-in-file-sync.md)

**Status:** ready-for-agent

- [ ] An idle steady-state round transfers no file content. One changed file in a large tree syncs without a full tree walk.
- [ ] Verify content after independent peer edits, directory moves, deletions, and reconnect. Restart with missing change state and verify that recovery rejects obsolete revisions.
- [ ] Keep admission in the direct transport adapter and content validation in the owner. Keep pairing and application calls unchanged.
