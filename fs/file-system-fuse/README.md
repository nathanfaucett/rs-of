# `file-system-fuse`

Linux mount adapter for Full Residency. See [services/storage-server](../../services/storage-server/README.md) for the integration.

## First check

Use the repository Rust toolchain. Use Linux. Real mounts also require /dev/fuse and mount permission. Run from the repository root.

```sh
cargo test --locked -p file-system-fuse --test validation
```

The tests check mount admission without a real mount.

## Reference

Linux FUSE adapter for an already opened `file-system::FileSystem`. The caller owns Catalog and Resource opening, authorization, synchronization, operation policy, and Residency. The adapter never opens transport or changes Residency.

## Current support

- Linux only, using fuse3 0.10 with Tokio and unprivileged `fusermount3` mounts. `/dev/fuse` and working unprivileged mount support are required.
- The root and every existing entry must have Full Residency. Every regular file's current Content Revision must be locally retained before the mount is exposed. Passthrough and incomplete Replicas are rejected without changing Residency or content.
- The mountpoint must be an existing empty directory distinct from the backing root. Native callers must re-establish Full Residency after reopening a native File System; mounting does not do it for them.
- Lookup, attributes, file open with optional `O_TRUNC`, size-only setattr, offset reads, ordinary and exclusive file creation, revision-checked offset and append writes, flush/fsync/release, mkdir, unlink, empty rmdir, no-replace file and directory-tree rename, directory open, stable-offset directory reads including `.` and `..`, and directory release are supported. Attribute and entry TTLs are zero; file I/O uses direct I/O and writeback caching is disabled. Ordinary create opens an existing regular file; exclusive create returns `EEXIST` for any existing entry without changing it. File and directory creation use the existing default modes. Mkdir creates one directory under an existing parent and returns `EEXIST` for either existing entry type. Unlink accepts only regular files. Rmdir accepts only directories and maps the public File System non-empty-directory error to `ENOTEMPTY`. The synthetic root cannot be deleted.
- Rename accepts ordinary calls and `RENAME_NOREPLACE` only when the destination is absent. It preserves every File Entry identity and file bytes, publishes readable Content Revisions through the existing staged-content and metadata transaction path, and never deletes a destination to emulate replacement. Same-type occupied destinations return `EEXIST`; cross-type rejection can return `ENOTDIR` or `EISDIR`. Moving a directory into its own subtree returns `EINVAL`. Other flags return `ENOSYS` from the adapter. Linux FUSE exposes that reply as `EINVAL` and disables later `rename2` calls on the affected mount; ordinary unflagged rename remains available.
- Attributes use existing kind/mode values, the mount owner's numeric UID/GID, and one fixed mount-time timestamp. `allow_other` is off. Unix modes are local metadata, not Resource authorization.
- Every admitted create, write, or truncation finishes the existing staged-content sync, publication, and metadata operation before success. Open-time and size-attribute truncation preserve File Entry identity and advance the owned handle revision. Shrinking removes trailing bytes; extension zero-fills new bytes, including extension from zero length. Flush, fsync, and release wait for relevant handle operations; they do not add a second commit protocol. Directory deletion uses the existing File System deletion tombstones. Truncate adds no second Tombstone or Content Revision mechanism and no schema or sync-protocol change. Duplicate creation returns `EEXIST`; missing entries return `ENOENT`; wrong types return `EISDIR` or `ENOTDIR`; non-empty directories return `ENOTEMPTY`; invalid input returns `EINVAL`; Passthrough mutations return `EROFS`; stale revisions return `ESTALE`; cancellation returns `ECANCELED`; denied operations return `EACCES`; unavailable content and unclassified storage failures return `EIO`. Specific underlying OS errors are preserved. Non-UTF-8 names return `EILSEQ`; invalid/reserved paths return `EINVAL`.
- Directory entries are snapshotted at `opendir`, so later namespace mutations do not change an existing directory stream. File handles remain bound to the opened path and Content Revision. After rename or unlink removes that path, handle reads and writes return `ENOENT`; recreation or replacement at that path returns `ESTALE`. Open the new path separately. File and directory handles share unique IDs and exactly-once adapter release. Call `MountGuard::unmount` and await it. Admitted handle operations finish before adapter handles close, and open operating-system descriptors become unusable. If open descriptors keep the normal unmount busy, the guard falls back to lazy unmount. The caller retains synchronization ownership and must stop its synchronization executor.

All mount mutations share adapter-local coordination, including the rmdir check-and-delete sequence. Handles for the same mounted path share one revision-bound core handle, so offset writes, append, open-time truncation, and size-attribute truncation advance every mounted handle without adapter-generated stale-write races. This applies across operating-system processes using the same mount. Independent File System callers and other Replicas are not locked; a conflicting external Content Revision fails with `ESTALE` instead of writing or truncating at an unchecked revision. Distributed locking and complete POSIX open-file behavior remain unsupported.

Only the size attribute is mutable. Requests containing mode, ownership, timestamp, or platform flag changes return `ENOSYS` before any requested size change. FUSE lock-owner context is not a persisted attribute. Editor-style truncate-and-write replacement is supported; atomic rename replacement, rename exchange, open-file path traversal after rename, recursive deletion, open-after-unlink guarantees, Passthrough retrieval, network callbacks, automatic synchronization, non-Linux platforms, and complete concurrent-writer POSIX behavior are not supported.

## Native synchronization qualification

Two native Storage Full Replicas passed the real Linux mount workflow over the authorized Iroh filesystem transport with explicit per-peer Resource and operation policy. The scenario covers mounted create/write/truncate/delete/no-replace rename, offline edits on both Replicas, Storage database reopen, convergence through the previous filesystem metadata protocol, stable File Entry identities, and unmount during active native synchronization. The new metadata protocol uses checked KV history and does not change the persisted format. This mount scenario has not qualified the new wire protocol.

Remote metadata does not materialize content. The caller must use the existing authorized fetch path before lookup, attributes, open, read, or directory iteration can use a newly arrived file. Missing content returns `EIO`, never an empty file. Already retained files remain readable without transport. Policy deselection and Device revocation deny later covered remote operations but do not themselves erase retained local bytes. Resource deletion blocks Resource reopen without promising local or remote erasure. Managed-copy cleanup or retirement enforces local-copy removal and denies mounted operations with `EACCES`.

This is one qualified Linux/Full scenario, not blanket M4 or multi-Device completion. Automatic Full materialization, Passthrough mounts, live kernel notifications, distributed locking, immediate global revocation, Windows, macOS, browser, and other platforms remain unqualified. In-memory transport tests supply focused lifecycle/fault evidence only.

The real kernel tests are ignored by default so environments without FUSE do not report a false pass. Run them explicitly when available:

```bash
cargo test -p file-system-fuse --test linux_mount -- --ignored --nocapture --test-threads=1
cargo test -p file-system-fuse --test linux_hardening -- --ignored --nocapture --test-threads=1
cargo test -p storage-server real_mount -- --ignored --nocapture --test-threads=1
```

Use the crate Rustdoc for the public mount API. Use `file-system` public integration tests for owned local handles and local content-length behavior.
