# `offs` — offline-first filesystem

`offs` owns filesystem paths, metadata, content, persistence, history, and reconciliation. It does not own Installation identity, Device authorization, or generic network routing.

## Device-local residency

- **Full** retains metadata and content.
- **Passthrough** retains metadata and reads content from an authorized available Full provider. It cannot write.
- **Resource deletion** creates a synchronized tombstone.
- **Deselection** removes only the selected Device's local replica; it does not delete the logical Resource.

Device approval and Resource Selection belong to the `of` Device and Storage contexts. See [target architecture](../docs/architecture.md).

## Catalog reconciliation and path deletion

Catalog snapshot import keeps one entry per Resource ID. A rename increments the logical catalog revision without changing the ID. Import keeps the greater live revision; at equal revisions it keeps the greater name in lexical order, with no name ordered before any name. A Resource tombstone takes precedence over every live revision. This changes the unreleased persisted catalog and snapshot schemas. Prior catalogs and snapshots are unsupported; there is no migration. This does not change the File Entry metadata sync protocol or add a Storage rename route.

`FileSystem::delete` deletes a regular file or an empty directory and records the usual synchronized path tombstone. A non-empty directory returns `DirectoryNotEmpty` without changing its subtree. Delete descendants explicitly before deleting their directories. FUSE maps this error to `ENOTEMPTY`.

`FileSystem::retire_file` permanently retires an immutable file path on a Full Replica, even if its metadata and bytes have not arrived. The synchronized marker takes precedence over later file revisions. A retired path is not listed, read, served, or available for reuse. Do not use this operation for paths that can change type, move, or hold descendants. This does not revoke copies at peers that have not received the marker. Unreferenced local bytes are reclaimed on a fresh open, not securely erased. The receiver checks the creation operations in each incoming marker snapshot or delta, not just the reconciled value. It rejects expiry, deletion, and edits even if they would lose reconciliation. An admitted content read finishes its storage read before retirement commits. Bytes already read can still be in flight; new reads fail. Devices must use metadata protocol v4 to exchange markers. Existing File Entry encodings are unchanged; there is no migration or older-protocol fallback. Do not open a Replica that has retirement markers with an older binary.

## Crates

| Crate              | Purpose                                             |
| ------------------ | --------------------------------------------------- |
| `file-system`      | Core filesystem and synchronization contracts       |
| `file-system-s3`   | Optional S3 content adapter for native File Systems |
| `file-system-fuse` | Linux FUSE mounts for Full-residency File Systems   |
| `file-system-wasm` | Browser WebAssembly bindings                        |

The TypeScript wrapper is `packages/file-system`. It is a private workspace package, not a published public SDK.

## File System operations by environment

This matrix compares the native Rust API with the public browser TypeScript
wrapper. Browser tests qualify Chromium only; the matrix adds no support claims.

| Operation                                                                              | Native Rust             | Browser TypeScript                                                                                                                                              |
| -------------------------------------------------------------------------------------- | ----------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Open a File System                                                                     | Native directory root   | Named OPFS and IndexedDB root; local-only or peer-enabled                                                                                                       |
| Open an existing managed Replica without creating one; remove a managed Replica        | Yes                     | Not exposed. These native lifecycle calls take an OS path; the browser uses origin-scoped roots and Web Locks.                                                  |
| Get an entry or its revision; list or scan a directory                                 | Yes                     | Yes                                                                                                                                                             |
| Read complete local content; check local presence or byte length                       | Yes                     | Yes; does not fetch missing content                                                                                                                             |
| Read in chunks or keep a revision-bound local file handle                              | Yes                     | Not exposed. The browser wrapper returns complete reads and takes explicit revisions for offset writes and truncation. This is an API limit, not an OPFS limit. |
| Create a file or directory; replace file content; write at an offset; append; truncate | Yes                     | Yes; browser offsets and lengths use `bigint`                                                                                                                   |
| Rename a path without replacement; delete a file or empty directory                    | Yes                     | Yes                                                                                                                                                             |
| Get or set local Residency                                                             | Yes                     | Yes; changing a local rule does not fetch remote content                                                                                                        |
| Exchange metadata; fetch or serve a revision                                           | Yes                     | Yes, with a peer-enabled root and caller-supplied ordered connections                                                                                           |
| Observe coalesced local metadata changes                                               | Yes                     | Yes, with `onMetadataChange`; a lagged listener reconciles again                                                                                                |
| Run a session manager for provider selection and fetch-on-promotion                    | Yes                     | Not exposed. The browser wrapper takes one explicit peer and connection per transfer; the caller fetches content before promotion.                              |
| Manage a Resource catalog                                                              | Yes                     | Not exposed. The wrapper opens individual roots, not catalogs. Rust WASM has a browser catalog backend.                                                         |
| Mount as an OS filesystem                                                              | Linux FUSE adapter only | No. Browser code cannot mount a FUSE filesystem.                                                                                                                |
| Release an open handle                                                                 | Drop Rust handle        | Call `close()`                                                                                                                                                  |

Truncate requires Full Residency and the current Content Revision. It returns a
new revision and zero-fills any extension. In the browser, staging uses memory
before OPFS publication. Local content length reports the current retained
revision only, without reading its bytes or adding size metadata. Neither
operation changes the native API, persisted format, or wire protocol.

## Development

```bash
cargo test -p file-system --all-targets
pnpm --filter @ofsdk/file-system run build
```

The WASM crate has its own lockfile and generated output. Build everything from this checkout; no sibling `offs` repository is required.

Filesystem synchronization is not qualified by SQL tests or mesh connectivity alone. Full/Passthrough behavior needs real application and multi-Device acceptance before it is presented as complete.

## Linux FUSE mounts

`file-system-fuse` mounts an already opened File System only when the root and every entry are Full-resident and all current content is locally retained. It supports lookup, attributes, offset reads, ordinary and exclusive file creation, revision-checked offset and append writes, open-time and size-attribute truncation, flush/fsync/close, directory creation, file unlink, empty-directory removal, no-replace file and directory-tree rename, and directory iteration with explicit unmount. Each admitted write, truncation, or file rename completes the existing durable Content Revision boundary before reporting success. Extension zero-fills new bytes. Other attribute mutations, atomic rename replacement, recursive deletion, Passthrough retrieval, non-Linux platforms, and complete concurrent-writer POSIX behavior are unsupported.

A real Linux scenario with two native Storage Full Replicas, authorized Iroh transport, explicit operation policy, authorized content fetch, offline edits, Storage reopen, and convergence was qualified before the current digest protocol. Remote metadata still requires explicit content materialization before mounted reads. This scenario does not establish blanket multi-Device, Passthrough, or other-platform support. See the [adapter overview](file-system-fuse/README.md) for mount prerequisites, test commands, and exact limits.
