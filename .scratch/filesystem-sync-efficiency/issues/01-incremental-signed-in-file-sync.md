# 01: Incremental signed-in file sync

**What to build:** Sync only the required Content Revisions after an ordinary Logger edit. Keep discovery in the File System owner and retain the existing SDK attachment. See the [spec](../spec.md).

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] An unchanged steady-state round opens no content sessions. A one-file edit in a large tree avoids a full walk and transfers only the required Content Revision.
- [ ] Verify bytes and current revisions through browser sync after concurrent replacement, rename, deletion, and interruption.
- [ ] Use bounded full reconciliation on first attach, explicit verification, or lost change state. Demonstrate recovery after restart. The app keeps no file queue.
