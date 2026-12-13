# `file-system`

Core offline-first filesystem crate for paths, file metadata, content, persistence, and reconciliation.

The crate owns stable file identities, content revisions, deletion tombstones, and Device-local Full/Passthrough residency. `of` owns Device approval, Resource Selection, authorization, and protocol-specific transport adapters.

Use the crate's Rustdoc and public integration tests as the API reference. `packages/file-system` contains the browser wrapper.

`file_sessions` and `exchange_ordered_metadata` require an explicit `OperationControl`; there is no default operation policy. In-memory transport is shared test support, not a production export. Browser synchronization uses ordered-frame methods and a required `canApply` callback.

```bash
cargo test -p file-system --all-targets
```

Do not infer remote content availability or multi-Device synchronization from local filesystem operations. Passthrough reads require an authorized available Full provider, and revocation takes effect only when learned.

`FileSessions::set_residency` explicitly materializes a file or directory subtree before setting its Full Residency rule. It fetches each missing current Content Revision through the authorized provider path. A failed transfer or concurrent metadata change leaves the rule unchanged; content fetched earlier can remain for the same revisions. More specific rules still take precedence. Promotion does not enable Passthrough mounts, automatic FUSE materialization, or background whole-Replica downloads.

Storage opens each native filesystem Replica in its own `databases/<user-subject>/<application-id>/<resource-id>.fs/` directory under the Device-configured Replica root. Catalog metadata stays outside that directory. Applications use the filesystem API, not the persistence directory. The parent Replica root is not a filesystem Resource.

`LocalFileHandle` owns a cheap `FileSystem` clone and remains revision-bound. `FileSystem::local_content_len` queries only locally retained revision length through the native or browser content store; it does not fetch remote content or add persisted size metadata. `FileSystem::create_file` atomically creates an empty regular file with the existing default mode in the serialized mutation path. Native and browser stores use the same staged Content Revision durability boundary; no schema or sync-protocol change is required. Native content staging stays inside the owning filesystem Replica. The stage is not a File Entry and is not synchronized separately.

`FileSystem::truncate` requires Full Residency and the current Content Revision. It preserves File Entry identity, shrinks or zero-fills extension, and returns the new Content Revision. `LocalFileHandle::truncate` advances the owned handle to that revision so subsequent writes use the new revision. Content is staged, synced, and published before metadata changes; failures before metadata commit preserve the prior visible revision and clean abandoned staging. Truncate uses the existing persisted File Entry and Content Revision formats and reaches peers as an ordinary revision. Filesystem metadata protocol v2 uses checked KV history v3. Native Iroh stream protocol v3 carries the same exchange; it rejects old stream versions. The initiator reconciles on first contact and on local changes or a responder wake. Content RPCs retain their revision-bound operations.

Before committing an incoming history batch, `offs` validates each touched path and its reconciled File Entry. Invalid paths, malformed metadata, nil identities or Content Revisions, invalid kinds or modes, and invalid provider IDs for the Replica's peer type reject that batch. Earlier batches stay committed. Direct access to a corrupt persisted entry reports its path. Listings and Replica-wide Residency and revision scans ignore corrupt entries; targeted Residency changes and directory renames fail if they would act on corrupt metadata. The wire and persisted formats are unchanged. Invalid existing entries are not repaired or migrated.
