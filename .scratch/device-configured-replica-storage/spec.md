# Device-configured Replica storage

Status: ready-for-agent

## Problem Statement

An operator cannot choose one location for a Device's Resource copies and get the same result in Unified and standalone deployments. Unified puts Resource contents in the shared Node database. Standalone derives separate locations from Storage server settings. The deployment mode changes where data lives and how a local copy is opened or removed. This also puts Unified Resource contents in the same file as Node state and service credentials.

## Solution

Device configuration supplies the local Replica root. Both deployments use that root and the same per-Resource layout for SQL, KV, and filesystem Replicas. Each Application filesystem Resource is an `offs` directory tree. An operator uses Management to configure which selected Devices retain its content and which retain only metadata. Storage authorizes and routes requests and sync sessions. It does not choose the location or replicate the entire directory tree that holds all Resources. Replace the old placement paths outright. Start with fresh stores; do not migrate or reopen old stores through a compatibility path.

## User Stories

1. As an operator, I want to set a Replica root on each Device, so that I can choose the disk or volume that holds its Resource copies.
2. As an operator, I want Unified and standalone to use the same layout, so that the way I start the services does not change where Resource contents live.
3. As an operator, I want each SQL, KV, and filesystem Replica to have a distinct on-disk location, so that I can identify a copy without inspecting the Node database.
4. As an operator, I want Replica contents separate from Node state and service credentials, so that changing the data volume does not require moving the Node database.
5. As an operator, I want an unavailable or invalid root to fail explicitly, so that a missing volume does not look like an empty Replica or cause writes elsewhere.
6. As an operator, I want a fresh setup and a clear error for recognized incompatible state, so that an old store is not silently replaced, adopted, or erased.
7. As a User, I want my Resources to remain in my User/Application namespace, so that another User, Application, or OAuth Client setting cannot redirect my data.
8. As a User, I want an authorized Replica to reopen after Device restart, so that I can keep working without downloading it again.
9. As a User, I want two approved Devices with different local roots to synchronize the same selected Resource, so that a disk path is not part of its identity.
10. As a User, I want deselection, deletion, and reselection to preserve their current protections, so that a retired handle cannot write to a new Replica at the same path.
11. As an operator, I want to set Full or Passthrough Residency for a selected filesystem Resource on a Device through Management, so that I can control which Devices retain its file contents.
12. As a User, I want a Passthrough Device to browse filesystem metadata and read content from an authorized available Full Replica, so that browsing does not require a local copy of every file.
13. As an Application developer, I want an Application filesystem Resource to be a directory tree with its own identity, so that I can use several independent filesystems without creating a second data model.
14. As an Application developer, I want named SQL sync to work without any disk path in the SDK, so that Password Manager can stay offline-first and use the same interface on any Node.

## Implementation Decisions

- Device configuration owns the trusted, Device-local Replica root. Node composition supplies that setting to the same Replica implementation in Unified and standalone. A path under Device-managed data can be the default, but there is no alternate root chosen by Storage based on deployment mode or failure. Do not publish local disk paths in HTTP, catalog, SDK, or sync contracts. A new UI for editing the local root is not required.
- Use one active Replica layout under the configured root: `databases/<user-subject>/<application-id>/<resource-id>.<ext>`. Use `.redb` for SQL, `.kv.redb` for KV, and `.fs/` for a filesystem directory. Use the canonical User subject and Application and Resource IDs, not display names, OAuth Client IDs, or peer-supplied path components. If SQL and KV use the same database Resource ID, their files remain distinct; do not mint a second Resource identity. Validate or safely encode path components and prevent path or symlink escape from the configured root.
- Storage retains Resource catalogs, authorization, and routing. Keep catalog metadata and desired state separate from Replica contents. After authorization, route through the same local Replica interface for reads, writes, provisioning, sync, and cleanup. `ofdb-sql`, `ofdb-kv`, and `offs` own opening, persistence, history, and reconciliation. Shared Node persistence may still hold control state; do not put durable Resource contents there or make Storage depend on raw backend namespaces to open them.
- Use `offs` (`fs/file-system`) per filesystem Resource. The `.fs/` directory is the local persistence root for that Replica, not a directory for Applications to edit directly. An Application may have multiple filesystem Resources in a User's namespace. Each has its own identity and root directory tree; a folder inside that tree is a File Entry, not a new Resource. Do not mount or sync the entire Replica root through `offs`. SQL and KV use their own stores and history protocols; do not put live database files under filesystem Passthrough or replicate them as files. A catalog entry without a local SQL/KV Replica is not a metadata-only database.
- Keep three controls separate: Device configuration supplies the root; Selection says which Devices should have a Replica; filesystem Residency says whether a selected Device retains content. In Management's Device configuration flow, reuse the existing authorized Residency operation and local `offs` enforcement. Full retains metadata and content. Passthrough retains metadata, denies writes, and reads a requested Content Revision only from an authorized available Full provider. If none can serve it, report content unavailable, not an empty file. Do not claim that the existing local-only Residency control can already configure a remote Device, and do not add a second Residency store or policy path.
- A Replica path is not evidence of permission or Selection. Keep existing browser authorization, native Device approval and Selection checks, and logical deletion rules. Reuse the existing Resource IDs, exact creation keys, SDK, and sync wire contracts. Sync exchanges Resource history, not a disk path or a copy of the host file.
- Catalog and inventory reads do not provision a Replica. Distinguish an authorized, explicit first creation from a missing or unavailable persisted copy. An unavailable configured root or unresolved cleanup must fail closed without recreating lost data or writing to another location. Preserve atomic publication and restart-safe cleanup. Keep retirement fencing independent of the path; do not use generation directories as alternate live locations. Reuse the canonical path only after the previous copy is retired and stale work cannot publish to it.
- Delete the deployment-specific content branches, shared-host Replica opens, and superseded standalone layout, including filesystem content trees and generation-based copy paths. Update all entry points and fixtures that use those paths. Do not remove generic persistence facilities that still serve unrelated control state. Replace obsolete documentation; keep current behavior and target design separate until the change lands.
- Compatibility decision: fresh server and Replica stores only. No migrations, version selectors, aliases, dual reads, fallback, or automatic import. Leave existing stores untouched. Where retained state identifies an incompatible layout, stop with a clear fresh-setup instruction; do not report it as successful empty storage. Do not change or erase browser IndexedDB vaults.

## Testing Decisions

- **Primary seam: Storage's public runtime and owner contracts with real Device configuration and persistence.** Extend the existing native replication and runtime integration tests. Run the same Resource workflow under Unified and standalone composition with isolated, explicitly configured roots. Provision and synchronize SQL, KV, and filesystem Replicas between authorized endpoints with different roots. Verify the canonical disk paths (part of the operator contract), restart, and read retained data through owner interfaces. Include two User/Application namespaces and SQL/KV with one Resource ID. Do not assert internal Redb tables or implementation calls.
- At the same seam, verify that catalog reads create nothing; denied requests and invalid paths do not open a copy; unavailable roots and recognized incompatible stores fail without writes or fallback; and deselection, deletion, and reselection do not let an old handle write to the new copy. Check that no Resource content is persisted in the shared Node store.
- Use the existing Residency owner seam to configure the same selected filesystem as Full on one Device and Passthrough on another. Verify nested directory metadata on both, no retained content or writes on Passthrough, reads from an authorized Full provider, and explicit unavailability if the provider is offline or unauthorized. Verify that another filesystem Resource in the same User/Application namespace is unaffected and that an unselected Device gets no Replica. Check the Management configuration flow against the target Device's reported mode; a successful save does not prove all content is available or cleanup has finished.
- **Product regression: the existing real-backend Password Manager browser flow.** Use normal Node setup with a configured Replica root. Verify offline use, named first upload, ciphertext on the server, and unlock in a fresh browser after restore. The Application must not receive or configure a server path. Use existing fixture launchers, not a production seed path.
- Run focused owner and browser tests, applicable Rust feature-powerset and Clippy checks, and contract checks if a public contract changes. Source review is not qualification.

## Out of Scope

- Moving existing Resource data, importing old layouts, relocating a live Replica, or changing browser vault data.
- New Resource types, new SDK or wire versions, a new sync algorithm, or a change to Resource identity.
- A new Device configuration system, remote disk-path editing, metadata-only SQL/KV Replicas, Storage inventory UI changes, and changes to IdP, Management, or Device approval policy.
- General redesign of control-state databases or generic database engine storage backends.

## Further Notes

- Advances [M2: Single-Node encrypted synchronization](../../docs/goal.md#m2--single-node-encrypted-synchronization) and [M3: Two-Device offline use and administration](../../docs/goal.md#m3--two-device-offline-use-and-administration).
- Current evidence: Unified injects a shared host into Storage. Standalone builds SQL/KV and filesystem paths from its service data directory. The current filesystem runtime has a separate layout, and local copy generations can change paths. The proposed Device-configured Replica root is a target, not an implemented Device contract. Current whole-filesystem Residency is a local Storage operation; Management's existing control is scoped to the native desktop owner.
