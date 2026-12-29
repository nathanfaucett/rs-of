# `file-system`

Core offline-first filesystem crate for paths, file metadata, content, persistence, and reconciliation.

The crate owns stable file identities, content revisions, deletion tombstones, and Device-local Full/Passthrough residency. `of` owns Device approval, Resource Selection, authorization, and protocol-specific transport adapters.

Use the crate's Rustdoc and public integration tests as the API reference. `packages/file-system` contains the browser wrapper.

## Quickstart

Run the [local example](examples/local.rs) from the repository root.
It opens a temporary native File System, sets Full Residency to permit writes,
creates a directory and file, writes and reads content, then drops the handle.

```bash
cargo run -p file-system --example local
```

## Synchronization and development

`file_sessions` and `exchange_ordered_metadata` require an explicit `OperationControl`; there is no default operation policy. In-memory transport is shared test support, not a production export. Browser synchronization uses ordered-frame methods and a required `canApply` callback.

```bash
cargo test -p file-system --all-targets
```

Do not infer remote content availability or multi-Device synchronization from local filesystem operations. Passthrough reads require an authorized available Full provider, and revocation takes effect only when learned.

`FileSessions::set_residency` explicitly materializes a file or directory subtree before setting its Full Residency rule. It fetches each missing current Content Revision through the authorized provider path. A failed transfer or concurrent metadata change leaves the rule unchanged; content fetched earlier can remain for the same revisions. More specific rules still take precedence. Promotion does not enable Passthrough mounts, automatic FUSE materialization, or background whole-Replica downloads.

Storage opens each native filesystem Replica in its own `databases/<user-subject>/<application-id>/<resource-id>.fs/` directory under the Device-configured Replica root. Catalog metadata stays outside that directory. Applications use the filesystem API, not the persistence directory. The parent Replica root is not a filesystem Resource.

`LocalFileHandle` owns a cheap `FileSystem` clone and remains revision-bound. `FileSystem::local_content_len` queries only locally retained revision length through the native or browser content store; it does not fetch remote content or add persisted size metadata. `FileSystem::create_file` atomically creates an empty regular file with the existing default mode in the serialized mutation path. Native and browser stores use the same staged Content Revision boundary. Native content staging stays inside the owning filesystem Replica. The stage is not a File Entry and is not synchronized separately.

`FileSystem::truncate` requires Full Residency and the current Content Revision. It preserves File Entry identity, shrinks or zero-fills extension, and returns the new Content Revision. `LocalFileHandle::truncate` advances the owned handle to that revision so subsequent writes use the new revision. Content is staged, synced, and published before metadata changes; failures before metadata commit preserve the prior visible revision and clean abandoned staging. Truncate reaches peers as an ordinary revision. Filesystem metadata protocol v4 uses checked KV history v4. Native Iroh stream protocol v5 carries the same exchange and live Resource catalog records; both reject old protocol versions. The initiator reconciles on first contact and on local changes or a responder wake. Content RPCs retain their revision-bound operations.

Before committing an incoming history batch, `offs` validates each touched path and its reconciled File Entry. Invalid paths, malformed metadata, nil identities or Content Revisions, invalid kinds or modes, and invalid provider IDs for the Replica's peer type reject that batch. Earlier batches stay committed. Direct access to a corrupt persisted entry reports its path. Listings and Replica-wide Residency and revision scans ignore corrupt entries; targeted Residency changes and directory renames fail if they would act on corrupt metadata. Invalid existing entries are not repaired or migrated. The retirement history check also rejects invalid incoming marker operations before KV import. It accepts only the creation operations in the current KV document layout. Recreate development Replicas that use the previous layout.

## Content publication and recovery

Native publication syncs staged bytes, renames the stage, then syncs the file-ID directory and its parent before committing metadata. Browser publication closes an OPFS temporary file before moving it to the revision name. It requires OPFS file moves; Chromium is tested. It does not expose an empty final file during a fetch.

On a fresh open, both stores hold the Replica's exclusive lease while removing abandoned stages and published revisions that no current File Entry references. This also removes superseded revisions. Content referenced by current metadata is kept, regardless of Residency. A shared open on an already active Replica does not run cleanup.

On Unix, a live native Replica keeps the identity of its directory. If the path points to a different directory, existing handles reject access, reopen fails, and retirement cannot remove the replacement. Restore the original directory before you retry removal.

Native process-exit tests cover interruption before file sync and after publication but before metadata commit. Browser tests cover unpublished and unreferenced OPFS files on reopen and a failed publication move. These tests do not certify power-loss durability or guarantee recovery from storage corruption. The persisted metadata and wire formats are unchanged by publication and cleanup.

## Content integrity

File Entry metadata requires `content_digest`: SHA-256 of the complete revision bytes, encoded as a JSON array of 32 unsigned bytes. Directories use `null`. The ordered file-session response carries the same field in Postcard (an option containing 32 raw bytes for a file). The revision ID remains a UUID.

Native and browser writes hash the exact staged bytes. Rename preserves the digest and checks any local copy it stages. Fetch, including Storage uploads, checks all staged bytes against the current File Entry before publication. A mismatch discards the stage, does not change metadata or replace retained bytes, and returns an integrity error. Metadata already synchronized before the transfer remains synchronized; its content stays unavailable until a valid fetch succeeds.

The digest detects corruption and inconsistency between metadata and bytes. It does not authenticate an authorized metadata author who can change both, does not check every local read, and does not replace application encryption. The unreleased persisted schema and sync wire formats changed without migration or a legacy path.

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

Native service hosts can use the [S3 content adapter](../file-system-s3/README.md).

Browser ordered metadata and content sessions have a 120-second deadline. On expiry, the handle cancels pending transfer work. The owner can finish a mutation that already passed publication admission. Reconcile metadata or check the exact revision before retry.
