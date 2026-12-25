# 08: Transfer only changed Content Revisions in browser File System sync

**What to build:** Browser File System sync opens upload or download WebSocket sessions only for File Entries whose Content Revision differs or is missing locally, instead of recursively scanning the whole tree and opening a WebSocket for every file on every round. See the [spec](../spec.md).

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent
**Work status:** resolved

- [ ] After metadata exchange, `watchStorageFileSystem` identifies dirty, pending-upload, or missing-content File Entries and opens upload/download sessions only for those paths.
- [ ] Unchanged File Entries whose local and remote Content Revisions match open zero WebSocket sessions on repeated rounds, focus, online, or pageshow wakeups.
- [ ] Full verification remains an explicit path for initial restore or gap recovery without weakening Content Revision digest verification or upload/download acknowledgments.
- [ ] SDK tests verify socket counts match only changed/missing files across repeated sync rounds, initial restore, and error recovery; existing browser File System sync behavior continues to pass.
