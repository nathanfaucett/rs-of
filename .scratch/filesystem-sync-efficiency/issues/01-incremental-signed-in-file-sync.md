# 01: Incremental signed-in file sync

**What to build:** Sync only the required Content Revisions after an ordinary Logger edit. Keep discovery in the File System owner and retain the existing SDK attachment. See the [spec](../spec.md).

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

Work status: resolved

- [x] An unchanged steady-state round opens no content sessions. A one-file edit in a large tree avoids a full walk and transfers only the required Content Revision.
- [x] Verify bytes and current revisions through browser sync after concurrent replacement, rename, deletion, and interruption.
- [x] Use bounded full reconciliation on first attach, explicit verification, or lost change state. Demonstrate recovery after restart. The app keeps no file queue.


## Comments

- The File System selects current Content Revisions from committed KV changes. The signed-in attachment keeps an in-memory checkpoint and uses four-session batches for full reconciliation. The Storage content protocol and persisted formats are unchanged.
- The owner and Chromium tests cover steady rounds, a one-file edit, interrupted replacement and rename, deletion, clean restore, and reopen.
- Chromium qualification covers the 64-file workload and the Logger photo workflow. The 100 MiB corpus did not qualify. The first run lost a content socket during upload. The isolated rerun lost its browser execution context during upload.
- Focused Clippy and the owner tests passed. The workspace test run stopped at `websocket_rechecks_token_after_waiting_for_metadata`. The focused Storage rerun reproduced its close assertion failure.
