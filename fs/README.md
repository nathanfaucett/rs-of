# Offline-first File System

Use the [File System](file-system/README.md) crate for paths, content, and history. Storage authorizes Resource access and Selection.

With the project Rust toolchain, run from the repository root:

```sh
cargo test --locked -p file-system --all-targets
```

The tests exercise the File System with disposable data.

- [File System behavior](behavior.md) covers Residency, tombstones, and native and browser API limits.
- [Browser File System](../packages/file-system/README.md) uses WASM, IndexedDB, and OPFS.
- [Linux FUSE](file-system-fuse/README.md) mounts an existing Full File System.
- [Persistence synchronization](../docs/persistence-sync.md) describes the app integration paths.
