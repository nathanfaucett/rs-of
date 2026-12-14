# Passthrough FUSE mounts with authorized content retrieval

Status: ready-for-agent

Work status: open

Advances [M4](../../docs/goal.md) filesystem Full/Passthrough Residency scenarios.

## Problem Statement

A User cannot currently mount a Passthrough File System Replica on Linux. The FUSE adapter requires Full Residency at the root and every descendant and requires every current Content Revision in the local content store before exposing the mount.

This prevents a User from keeping a metadata-only Replica and retrieving files from another Device or remote Storage on demand. It also prevents a network-capable mount from reading a Full Replica whose metadata has arrived before its content.

The core File System and Storage protocols already provide authorized Content Revision transfer. The missing behavior is the mount-facing connection between those protocols and operating-system file operations. The current mount API has no retrieval configuration, file attributes derive size from local content, and all reads use local content only. Removing the Full-only validation without addressing those behaviors would produce errors rather than working Passthrough files.

## Solution

A caller will be able to choose a local-only mount or an on-demand-content mount. Local-only remains the default and preserves the current Full-and-local validation. An on-demand mount accepts an asynchronous exact-Content-Revision retriever supplied by the caller.

Storage will provide retrieval implementations for authorized device-to-device Iroh sessions and the existing remote Storage WebSocket download path. The FUSE adapter will not construct transports, acquire credentials, select Resources, or make authorization decisions.

A network-capable mount will expose synchronized metadata, including correct file sizes, without fetching file content during lookup, attribute, or directory operations. Opening or reading a file will ensure that its exact current Content Revision is locally available, fetching and publishing it through the existing authorized path when necessary. Later reads can use retained content without a network.

Passthrough remains read-only. Retrieval does not change Residency, Selection, Resource ownership, or provider metadata. The mount will not download a whole Replica in the background.

## User Stories

1. As a User, I want to mount a Passthrough Replica, so that I can use ordinary Linux file operations without first downloading every file.
2. As a User, I want to browse directories without an available provider, so that I can inspect synchronized paths while offline.
3. As a User, I want correct file types, modes, and sizes before content retrieval, so that ordinary metadata operations do not report false empty files.
4. As a User, I want file sizes available without fetching content, so that directory and attribute operations do not cause unexpected network use or storage use.
5. As a User, I want to choose an authorized Device as the content source, so that I can retrieve files directly from another Device.
6. As a User, I want to choose remote Storage as the content source, so that I can retrieve files when a suitable Device provider is unavailable or unwanted.
7. As an application developer, I want one mount-facing retrieval contract for both sources, so that FUSE code does not depend on Iroh, HTTP, WebSocket, OAuth, or Storage policy.
8. As an application developer, I want local-only mounting to remain the default, so that opening a mount cannot enable network access accidentally.
9. As a User, I want metadata synchronization and content retrieval to remain separate, so that receiving a file name does not imply that its bytes are local.
10. As a User, I want only files I access to be retrieved, so that mounting does not become a background whole-Replica download.
11. As a User, I want a fetched file to use the Content Revision I opened, so that concurrent remote edits cannot substitute different bytes.
12. As a User, I want fetched bytes checked against their Content Revision digest and declared length, so that corrupt or inconsistent content is never published as a successful read.
13. As a User, I want retained content readable offline, so that losing the provider does not invalidate files already fetched.
14. As a User, I want an unavailable provider to produce a clear I/O failure, so that I never receive false success or a false empty file.
15. As a User, I want denied retrieval to preserve the existing permission error behavior, so that transport failure is not confused with authorization failure.
16. As a User, I want concurrent opens of one missing Content Revision to share retrieval work, so that one file is not downloaded repeatedly at the same time.
17. As a User, I want a Content Revision change during retrieval to produce a stale-revision result or a clean retry under explicit bounds, so that an operation cannot silently mix revisions.
18. As a User, I want Passthrough writes and mutations to remain read-only, so that a mount does not bypass the File System Residency contract.
19. As a User, I want supported writes to Full-resident paths in a mixed mount to keep working, so that enabling retrieval does not remove existing Full behavior.
20. As a User, I want fetching a Passthrough file to leave its Residency unchanged, so that caching bytes does not silently promote a path or subtree to Full.
21. As a User, I want explicit Full promotion to retain its existing materialization behavior, so that on-demand mounting does not replace explicit Residency control.
22. As a User, I want newly synchronized metadata to become visible through subsequent operating-system operations, so that the existing zero-cache mount behavior remains useful.
23. As a User, I want no automatic metadata synchronization to be started by the mount, so that the Storage runtime remains the single synchronization owner.
24. As a User, I want unmount to stop new retrieval and release adapter-owned work, so that a mount cannot leave network tasks or handles behind.
25. As a User, I want cancellation and provider failure to leave the previous visible Content Revision intact, so that failed retrieval does not damage existing data.
26. As a User, I want reopened Replicas to keep valid retained content, so that on-demand retrieval uses the existing durable publication and recovery boundary.
27. As a Storage operator, I want Device approval, exact Resource Selection, Resource access, and operation policy enforced by the existing owners, so that a mount creates no alternate authorization path.
28. As a Storage operator, I want P2P retrieval limited to reachable advertised Full providers, so that provider metadata and transport reachability remain meaningful.
29. As a Storage operator, I want remote Storage downloads to use the existing User/Application Resource namespace and authorization contract, so that remote retrieval cannot cross Resource boundaries.
30. As a Storage operator, I want a Passthrough Replica to remain unable to serve remote content merely because it has cached bytes, so that provider Residency rules stay consistent.
31. As an application developer, I want one mount configuration to work with mixed Full and Passthrough subtrees, so that Residency rules can remain path-specific.
32. As an application developer, I want an explicit persisted-data and wire-protocol decision for synchronized file size, so that the unreleased formats do not acquire accidental compatibility behavior.
33. As a maintainer, I want real Linux acceptance through both Storage transports, so that protocol unit tests are not presented as proof of Passthrough mount support.
34. As a maintainer, I want support documentation to distinguish implemented behavior from broader unqualified filesystem synchronization, so that this feature does not imply blanket M4 or multi-Device completion.

## Implementation Decisions

- Extend the public FUSE mount configuration with two explicit behaviors: local-only and on-demand content. Local-only is the default and retains the existing validation and offline behavior.
- Define an asynchronous mount-facing content retriever that accepts stable file identity and exact Content Revision requirements. Its successful result means the requested revision is published in the local content store and can be read through the existing local handle boundary.
- Keep the retriever independent of transport and principal types. The FUSE crate owns only mount adaptation, request coordination, and mapping retrieval outcomes to filesystem errors.
- Put the P2P and remote Storage retriever implementations in the Storage composition boundary. Reuse the existing authorized File System session and ordered-download machinery rather than adding a second content protocol.
- Extend the core fetch operation where necessary to require an expected Content Revision. Do not implement exact-revision mounting by fetching whatever revision happens to be current and returning it without a later identity check.
- For P2P, select only a provider advertised by current metadata and reachable through the configured authorized transport. Apply Device approval, exact Selection, Resource authorization, and operation policy at the existing admission and execution boundaries.
- For remote Storage, use the existing exact Resource namespace and WebSocket download flow. Preserve its current token and action requirements; changing Storage authorization policy is not part of this feature.
- Require a remote Storage provider to satisfy the existing Full-provider content-serving rule. Do not turn a Passthrough Replica with cached bytes into a transparent upstream provider.
- Allow an on-demand mount to contain Full and Passthrough paths and missing current content. Retrieve missing bytes for either Residency mode when an operation needs them, but never change the mode as a side effect.
- Keep mount startup free of whole-tree content retrieval. Metadata validation may traverse known entries, but content transfer begins only when an operation needs file bytes.
- Make lookup, attribute, open-directory, and directory-iteration operations metadata-only. They must not fetch file content.
- Ensure content at file open and recheck it on read when necessary. Use the same exact-revision ensure operation in both places so later eviction or incomplete admission cannot bypass retrieval.
- Add synchronized content length to regular File Entry metadata. Directories have no file content length. Expose that length through the existing public entry metadata used by the mount.
- Stop deriving Passthrough file attributes from local content availability. Use synchronized content length for all current file attributes and retain the existing local-content-length query for callers that explicitly need local availability information.
- Validate declared content length during local writes, truncation, fetch, upload, download, and publication. A length or digest mismatch discards staged content and preserves the prior visible revision.
- Treat synchronized content length as integrity metadata, not as independent proof of authenticity. The existing digest and authorization properties remain necessary.
- Coordinate concurrent retrieval by stable file identity and Content Revision. Concurrent operating-system operations for the same missing revision share one transfer; different revisions do not share a result.
- Do not hold the adapter mutation lock, a shared file-handle lock, or the core execution lock across network I/O. Recheck path identity, revision, Residency, and local availability after retrieval.
- If current metadata changes during retrieval, never return fetched bytes as the new revision. Return the established stale-revision error or perform a narrowly bounded retry that restarts validation and retrieval from the new current revision.
- Reuse current error mapping: unavailable content or providers produce I/O failure, stale revisions produce `ESTALE`, Passthrough mutation produces `EROFS`, denied operations produce `EACCES`, and cancellation produces `ECANCELED`.
- Preserve direct I/O, zero metadata cache lifetimes, revision-bound handles, durable staged publication, and existing Full-path mutation behavior.
- Leave synchronization executor ownership with the caller. Unmount prevents new adapter retrieval, cancels adapter waiting, closes adapter handles, and leaves no adapter-owned retrieval task. It does not stop the caller's broader Storage runtime.
- Do not add automatic cache eviction, an LRU, a new cache database, background prefetch, remote range reads, or a second local content store. Fetched revisions use the existing content publication and cleanup rules.
- The project is unreleased. Adding synchronized content length is an explicit breaking persisted-metadata and filesystem wire-protocol change. Reject old affected formats and protocols, update their versions and generated contracts, and provide no migration, compatibility shim, or dual decoder.
- Update current-support documentation and Rustdoc with the new mount configuration, exact transport qualification, offline behavior, protocol compatibility decision, and remaining limits. Do not claim general filesystem convergence or Passthrough support beyond the accepted scenarios.

## Testing Decisions

- Use one new acceptance-test seam: real Linux operating-system calls through the public FUSE mount composed with the actual Storage runtime. Run the same external mount behavior with an authorized device-to-device Iroh Full provider and with the existing remote Storage WebSocket download provider.
- Test external behavior through path lookup, metadata, directory iteration, file open, offset read, attempted mutation, offline access, errors, and unmount. Use public File System queries only where the test must prove Residency or local-content availability. Do not couple acceptance tests to private adapter state.
- In both variants, begin with synchronized metadata and absent content on a Passthrough Replica. Prove correct file size and directory visibility without retrieval, then open and read one file and prove exact bytes and local publication.
- Prove that opening one file does not retrieve a sibling file, fetching does not change Residency, and subsequent retained reads succeed after the provider becomes unavailable.
- Prove that an unavailable or unauthorized provider cannot produce false success, zero bytes, published partial content, or replacement of a previous visible revision.
- Prove that Passthrough mutation returns `EROFS`, supported Full-path mutation still works in a mixed mount, and a Passthrough provider with cached bytes still cannot serve remote file operations.
- Prove exact-revision behavior with a provider-side metadata change during transfer. The mounted operation must return stale or complete one explicit bounded retry; it must never combine metadata and bytes from different revisions.
- Prove concurrent opens of the same missing revision result in one provider transfer and the same bytes for every caller. Cover different revisions independently.
- Cover digest mismatch and declared-length mismatch at the real owner boundary. Verify discarded staging, unchanged metadata, unchanged prior content, and no successful mounted read.
- Cover cancellation and unmount during retrieval. Verify no later adapter open succeeds, no adapter retrieval task remains, existing caller synchronization ownership is preserved, and cleanup succeeds.
- Cover reopen after successful publication and after interrupted publication using the existing core recovery seam where real-kernel fault injection is not practical.
- Retain the existing local-only real-kernel scenarios as regression checks. Local-only must still reject Passthrough and incomplete Full mounts without changing Residency or content and must perform no retrieval.
- Add focused lower-level tests only for behavior that is impractical to force through the real mount seam, including exact-revision fetch races, shared-request coordination, lock boundaries, and content-length validation. Do not create a second transport-level acceptance suite.
- Prior art is the existing FUSE real-kernel mount and hardening suites, Storage Iroh filesystem transport tests, Storage WebSocket filesystem synchronization tests, core authorized-fetch and publication-fault tests, and the earlier synchronized Full-mount acceptance workflow. Earlier qualification used an older protocol and is not current evidence.
- Run focused core, FUSE, and Storage checks first. Explicitly run the ignored real Linux tests with `/dev/fuse` and unprivileged mount support. Finish with the change-appropriate curated Rust tests, formatting, Clippy, CRAP, generated-contract checks, and documentation checks required by repository policy.
- Record unavailable kernel, transport, or platform checks as unrun. In-memory tests and mounted routes alone do not qualify either Passthrough provider variant.

## Out of Scope

- Passthrough writes, remote write handles, distributed locking, or complete concurrent-writer POSIX behavior.
- Automatic whole-Replica materialization, background prefetch, predictive downloads, or a new cache-eviction policy.
- Remote range streaming or mounting a remote Resource without a local File System Replica and synchronized metadata.
- Automatic metadata synchronization, transparent multihop forwarding, or using arbitrary Endpoints as providers.
- Changes to Device approval, Selection ownership, Resource namespaces, token action requirements, or revocation semantics.
- Immediate global revocation, guaranteed remote erasure, or new cleanup guarantees.
- Live kernel notifications, atomic rename replacement, open-after-unlink guarantees, or other unrelated POSIX additions.
- Windows, macOS, browser, or other non-Linux mount support.
- A new transport, remote content protocol, authorization service, or FUSE-owned credential configuration.
- A product settings UI or persisted application mount configuration. This feature supplies the public mount and Storage composition contracts; product integration is separate work.
- Migration from old affected persisted metadata or wire protocols.
- A claim of complete M4, general two-Device offline convergence, or broad multi-Device filesystem support.

## Further Notes

Current core behavior already separates metadata exchange from content availability and provides explicit authorized fetch. Full promotion through the session executor already materializes missing descendants before applying a Full rule. This specification adds transparent exact-revision retrieval to the mount; it does not replace those operations.

The current FUSE attribute path needs local bytes solely to obtain file size. Synchronized content length is therefore required for useful offline Passthrough metadata behavior. Fetching whole files from lookup or attribute callbacks would hide the missing metadata but would violate on-demand access expectations and is not an accepted alternative.

Current Storage qualification is narrower than the target architecture. Connected-peer metadata exchange and focused transfer tests do not establish broad filesystem synchronization, offline convergence, or complete revocation. This feature must state and retain those limits.

No implementation or runtime qualification was performed while preparing this specification.

## Comments

- Confirmed acceptance seam: real Linux filesystem calls through the public FUSE mount and actual Storage runtime, with separate authorized Iroh Device-provider and remote Storage WebSocket-provider variants. Lower-level tests are limited to edge cases that the acceptance seam cannot force reliably.
