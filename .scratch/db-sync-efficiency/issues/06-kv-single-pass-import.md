# 06: Make KV change and snapshot import single-pass

**What to build:** Importing KV incremental changes or snapshots (also used by File System metadata sync) loads, validates, and merges each affected document once instead of repeating full loads, history walks, and re-serializations. See the [spec](../spec.md).

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent
**Work status:** resolved

- [x] `KvTransaction::import_changes` and `KvTransaction::import_snapshot` share an internal helper that passes the already-loaded document and head state without reloading from storage.
- [x] Dirty/changed detection compares head hashes directly rather than extracting full `KvHistory` before and after every import.
- [x] Internal documents built by `import_changes` skip redundant full `document.save() != payload` round-trip encoding while untrusted wire snapshots keep canonical validation.
- [x] Missing-dependency rollback, Tombstone precedence, newer-Generation replacement, and invalid-hash rejection preserve existing behavior.
- [x] Store tests verify behavior for changes, snapshots, Tombstones, Generations, and missing dependencies with single-pass document load/merge counts.
