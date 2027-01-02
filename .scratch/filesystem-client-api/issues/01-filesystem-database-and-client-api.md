# Separate the File System control, operation, and sync APIs

Status: ready-for-agent

Work status: resolved

User outcome:
Application developers can open, operate, and synchronize an independent File System with clear embedded and remote operation contracts. The SDK remains a DX wrapper and does not own core File System behavior.

Scope:

- Add `FileSystem` embedded and remote handle lifecycle and derived client operations.
- Add `FileClient` for path metadata, content, scans, directories, and transactions.
- Keep metadata and content synchronization on `FileSystem`.
- Keep SDK direct and Storage attachments above these interfaces.
- Remove obsolete combined public operation and sync methods.

Non-goals:

- No new transport discovery or scheduling.
- No new remote service endpoint or wire protocol.
- No persistence format or protocol version change.
- No SDK ownership of File System operations.
- No compatibility shims or data migrations.

Acceptance checks:

- A native or browser caller can open a root and create a `FileClient` without a peer or sync transport.
- A local-only root works without SDK sign-in, discovery, or network access.
- Operation handles share the same committed state and reject stale operations after root close or retirement.
- Embedded and remote operation adapters use the same public operation semantics and stable error categories.
- A transaction pins one revision, commits atomically, and rolls back all staged mutations on rollback or failure.
- Metadata sync and content sync are separate operations owned by `FileSystem`.
- Admission loss stops metadata apply and content publication.
- An interrupted session does not roll back earlier complete batches.
- A later session resumes reconciliation without restoring deleted paths.
- Residency remains control policy and does not appear as remote CRUD policy.
- Public Rust and browser declarations contain no obsolete combined operation or sync API.
- SDK direct and Storage attachments detach before closing their File System handles.
- Focused native and browser conformance tests pass.

Dependencies:

- Public Rust File System façade.
- Browser WASM and TypeScript wrapper.
- Approved peer and Storage transports.
- SDK direct and Storage attachment paths.

## Comments

Implemented the control and operation split in Rust, WASM and TypeScript. Updated SDK attachments, Logger, FUSE, Storage and Node callers. Remote clients use caller-supplied adapters. The remote owner controls synchronization and Residency. Public APIs changed without shims. Stored data and wire formats did not change.

Review fixes cover transaction digest checks and savepoints, cancellation before eviction or metadata apply, late browser attachments, remote deadline cleanup and Logger open failures.

Validation on the integration branch

- File System passed 136 native tests, Clippy with warnings denied, and 23 Chromium tests.
- SDK passed 316 unit tests and 48 browser tests. The initial run lacked the SQL browser bundle. All 25 affected peer tests passed after building it.
- Logger passed 111 tests and a separate open failure and retry test.
- File System, SDK and Logger passed builds, type checks and lint.

The full workspace Rust suite and signed-in Storage process tests were not rerun during final review. Browser coverage is limited to Chromium.
