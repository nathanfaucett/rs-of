# `file-system`

Core offline-first filesystem crate for paths, file metadata, content, persistence, and reconciliation.

The crate owns stable file identities, content revisions, deletion tombstones, and Device-local Full/Passthrough residency. `of` owns Device approval, Sync Rules, authorization, and protocol-specific transport adapters.

Use the crate's Rustdoc and public integration tests as the API reference. `packages/file-system` contains the browser wrapper.

## Quickstart

Use the repository Rust toolchain. Run the [local example](examples/local.rs) from the repository root.
It opens a temporary native File System, sets Full Residency to permit writes,
creates a directory and file, writes and reads content, then closes the File System.

```bash
cargo run --locked -p file-system --example local
```

The example checks that the read returns the bytes it wrote and removes the temporary directory.

## Handles

`FileSystem` is the control handle. It owns open, close, Residency, readiness, watermarks, change
subscription, and synchronization. `FileSystem::client` gives a `FileClient`, which owns path reads,
path changes, and transactions. Both are cheap to clone.

| Constructor                             | Content and metadata      | Synchronization |
| --------------------------------------- | ------------------------- | --------------- |
| `open`, `open_replica`, `open_existing` | Persistent                | Yes             |
| `open_local`                            | Persistent                | Unsupported     |
| `in_memory`                             | Lost with the last handle | Unsupported     |
| `connect(adapter)`                      | Owned by the adapter      | Unsupported     |

`FileSystem::close` stops all clones, clients, open files, and transactions of that open. They fail with
`Error::Closed`. Admitted mutations finish before the root is released. Close cancels pending sync waits and prevents admission of later batches. Earlier commits remain in place. A separate open of the same root
continues. A dropped client affects only itself. A live client keeps the root open after the `FileSystem` is dropped.

`FileClient::transaction` stages changes against one pinned revision of the File System. Reads in the transaction
see its staged changes. `commit` applies all of them in one metadata commit, or none. It returns
`Error::StaleRevision` if another change committed after the transaction started. An open transaction does not block
other writers. Rollback, drop, and a failed commit remove the staged content.

`FileOperations` is the object-safe contract for a remote File System. The caller supplies the adapter and its
transport; this crate defines no wire protocol for it. `FileClient::with_deadline` limits only calls to an adapter.
`Error::Timeout` does not show whether the remote change committed. Read again before you retry.

`Error::kind` gives a stable category. Synchronization returns `SyncError`, and `SyncError::is_retryable` shows if a
new session can succeed without a change of data, limits, or access.

## Synchronization and development

`FileSystem::file_sessions`, `exchange_metadata`, `fetch_file`, and `serve_file` require an explicit `OperationControl`; there is no default operation policy. In-memory transport is shared test support, not a production export. Browser synchronization uses a `SyncAttachment` over ordered frames and a required `canApply` callback.

```bash
cargo test -p file-system --all-targets
```

Do not infer remote content availability or multi-Device synchronization from local filesystem operations. Passthrough reads require an authorized available Full provider, and revocation takes effect only when learned.

`FileSessions::set_residency` explicitly materializes a file or directory subtree before setting its Full Residency rule. It fetches each missing current Content Revision through the authorized provider path. A failed transfer or concurrent metadata change leaves the rule unchanged; content fetched earlier can remain for the same revisions. More specific rules still take precedence. Promotion does not enable Passthrough mounts, automatic FUSE materialization, or background whole-Replica downloads.

Storage opens each native filesystem Replica in its own `databases/<user-subject>/<application-id>/<resource-id>.fs/` directory under the Device-configured Replica root. Catalog metadata stays outside that directory. Applications use the filesystem API, not the persistence directory. The parent Replica root is not a filesystem Resource.

`OpenFile` is revision-bound. `FileClient::local_content_len` queries only locally retained revision length through the native or browser content store; it does not fetch remote content or add persisted size metadata. `FileClient::create_file` atomically creates an empty regular file with the existing default mode in the serialized mutation path. Native and browser stores use the same staged Content Revision boundary. Native content staging stays inside the owning filesystem Replica. The stage is not a File Entry and is not synchronized separately.

`FileClient::truncate` requires Full Residency and the current Content Revision. It preserves File Entry identity, shrinks or zero-fills extension, and returns the new Content Revision. `OpenFile::truncate` advances the owned handle to that revision so subsequent writes use the new revision. Content is staged, synced, and published before metadata changes; failures before metadata commit preserve the prior visible revision and clean abandoned staging. Truncate reaches peers as an ordinary revision. File System metadata uses the checked KV history protocol. Native Iroh carries the same exchange and live Resource catalog records. The initiator reconciles on first contact and on local changes or a responder wake. Both peers retain their metadata checkpoints on the stream. A new stream starts a full comparison. Browser adapters keep independent metadata and content progress. Content RPCs retain their revision-bound operations.

Before committing an incoming history batch, `offs` validates each touched path and its reconciled File Entry. Invalid paths, malformed metadata, nil identities or Content Revisions, invalid kinds or modes, and invalid provider IDs for the Replica's peer type reject that batch. Earlier batches stay committed. Direct access to a corrupt persisted entry reports its path. Listings and Replica-wide Residency and revision scans ignore corrupt entries; targeted Residency changes and directory renames fail if they would act on corrupt metadata. Invalid existing entries are not repaired or migrated. The retirement history check also rejects invalid incoming marker operations before KV import. It accepts only the creation operations in the current KV document layout. Recreate development Replicas that use the previous layout.

## Directory conflicts and moves

Directory and regular file entries use separate metadata keys. A live child keeps
its ancestors navigable when an explicit directory entry has been deleted or has
yet to arrive. All Replicas derive the same directory identity from the path when
there is no explicit directory entry.

A directory takes precedence at a path shared with a regular file. The regular
file is available below it as `.offs-conflict`, with its original identity, Content
Revision, and providers. The File System reserves this name. Users can read,
edit, move, or delete the file there. A permanent retirement marker hides its
path and the subtree below it, including any conflict file.

During a rename, each source entry retains its old revision until the destination
Generation arrives. A subsequent destination Generation or a destination
Tombstone also completes the move at that entry. This keeps old children
reachable if metadata exchange stops between commits. An offline move on a Replica
with only metadata preserves the Content Revision and its provider binding.

Listing uses bounded metadata ranges and checks retirement at candidate paths
and their ancestors. Synchronized Content Revision digests also have a durable,
Replica-local binding. This validates aliases across distinct paths and commits.
Routine metadata apply can reuse successful byte verification for an immutable
retained revision. Explicit integrity checks read the bytes again.

Recreate development Replicas for this metadata layout. The ordered file byte
session still uses a path and Content Revision.

## Content publication and recovery

Native publication syncs staged bytes, renames the stage, then syncs the file-ID directory and its parent before committing metadata. Browser publication closes an OPFS temporary file before moving it to the revision name. It requires OPFS file moves; Chromium is tested. It does not expose an empty final file during a fetch.

On a fresh open, both stores hold the Replica's exclusive lease while removing abandoned stages and published revisions that no current File Entry references. This also removes superseded revisions. Content referenced by current metadata is kept, regardless of Residency. A shared open on an already active Replica does not run cleanup.

On Unix, a live native Replica keeps the identity of its directory. If the path points to a different directory, existing handles reject access, reopen fails, and retirement cannot remove the replacement. Restore the original directory before you retry removal.

Native process-exit tests cover interruption before file sync and after publication but before metadata commit. Browser tests cover unpublished and unreferenced OPFS files on reopen and a failed publication move. These tests do not certify power-loss durability or guarantee recovery from storage corruption. The file byte session format is unchanged by publication and cleanup.

## Content integrity

File Entry metadata requires `content_digest`: SHA-256 of the complete revision bytes, encoded as a JSON array of 32 unsigned bytes. Directories use `null`. The ordered file-session response carries the same field in Postcard (an option containing 32 raw bytes for a file). The revision ID remains a UUID.

Native and browser writes hash the exact staged bytes. Rename preserves the digest and checks any local copy it stages. Fetch, including Storage uploads, checks all staged bytes against the current File Entry before publication. A mismatch discards the stage, does not change metadata or replace retained bytes, and returns an integrity error. Metadata already synchronized before the transfer remains synchronized; its content stays unavailable until a valid fetch succeeds.

The digest detects corruption and inconsistency between metadata and bytes. It does not authenticate an authorized metadata author who can change both, does not check every local read, and does not replace application encryption.

## External content adapters

Native Rust and browser Rust/WASM can publish and fetch a current file revision
through a caller-supplied content adapter. The adapter receives the file ID,
revision ID, and expected digest. The caller selects the File System scope,
authorizes each operation, and supplies a byte limit. The adapter enforces its
transfer deadline and bounds downloads before buffering them. These operations
buffer one bounded revision in memory.

Publication requires a Full path and locally retained bytes that match the
complete digest. Fetch checks the current revision and stages and verifies the
complete response before retaining it. An explicit fetch can retain bytes for
a Passthrough path, as a peer fetch can. It leaves the Residency rule unchanged.
Metadata exchange continues independently and does not establish content
availability. The adapter seam changes no persisted format or wire protocol.
The TypeScript wrapper continues to use ordered peer transfers.

Browser ordered metadata and content sessions have a 120-second deadline. On expiry, the handle cancels pending transfer work. The owner can finish a mutation that already passed publication admission. Reconcile metadata or check the exact revision before retry.
