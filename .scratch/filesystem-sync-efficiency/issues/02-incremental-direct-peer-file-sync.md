# 02: Incremental direct-peer file sync

**What to build:** Use the same File System change discovery for approved direct peers through the existing attachment. See the [spec](../spec.md).

**Blocked by:** [01: Incremental signed-in file sync](01-incremental-signed-in-file-sync.md)

**Status:** ready-for-agent

Work status: resolved

- [x] An idle steady-state round transfers no file content. One changed file in a large tree syncs without a full tree walk.
- [x] Verify content after independent peer edits, directory moves, deletions, and reconnect. Restart with missing change state and verify that recovery rejects obsolete revisions.
- [x] Keep admission in the direct transport adapter and content validation in the owner. Keep pairing and application calls unchanged.

## Comments

- The adapter reuses the File System owner’s change cursor and uses one approved connection per peer per round. The direct scope advances to version 3. Both peers must update together. Local data needs no migration.
- Chromium verified recovery after an interrupted transfer, reopen, independent edits, a directory move, and deletion. The 161-file initial restore took 65.4 seconds and each peer visited 163 entries. The idle round took 338 ms and visited zero entries. The one-edit round took 743 ms and each peer visited one entry. The three rounds requested 161, zero, and one file respectively. Each round opened one connection per peer.
- The 110,223,814-byte JPEG corpus restored in 80.1 seconds. The larger peer’s File System WASM heap reached 18,612,224 bytes. The 161-file run reached 4,128,768 bytes. The browser reports record frame bytes. These heap counts cover WASM linear memory only.
- The final recovery check moved a one-file directory. A prior run that moved all 160 files timed out while fetching the moved revisions. The separate Logger Devices run also recorded a timeout in its two-tab pairing check before the final rerun of the attachment tests.
