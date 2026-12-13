# File System sync boundary hardening

Status: ready-for-agent

Work status: resolved

Advances [M4](../../docs/goal.md) (filesystem synchronization end-to-end); it supports, but does not by itself complete, the M3 two-Device convergence workflow.

## Problem Statement

A User's File System must synchronize between Devices and browsers through Storage without silently losing authorization, availability, or integrity guarantees. A boundary review found that the intended split — `offs` owns paths, File Entry metadata, content, persistence, and reconciliation; Storage owns Resource access, Selection, and authorized transport — is correctly wired on the native Iroh and Storage WebSocket production paths, but the edges around it are unsafe:

1. Authorization is optional at the sync executor. The default operation policy admits every peer operation, and the public browser bindings expose sync entry points that keep that default. An embedder that forgets to inject policy gets an allow-all executor with no warning.
2. Metadata sync is full-state gossip under a fixed 1 MiB frame cap. Every local change and every connection exports and sends every metadata snapshot. A File System whose metadata outgrows the cap can never synchronize, and below the cap each write costs full-metadata network traffic.
3. Imported File Entry metadata is not validated at the sync boundary, and one undecodable entry fails whole-replica operations such as listing, rename, Residency verification, and revision lookup. Peer identity is persisted inside File Entry metadata but is never validated; the browser default peer id is not a real Endpoint key and would poison native replicas if used for sync.
4. Promoting a directory subtree to Full Residency through the sync facade cannot work, because the facade tries to fetch the directory itself as if it were a file.
5. Content integrity is not bound to Content Revisions. Revisions are caller-chosen UUIDs, so an authorized but faulty or malicious provider can supply arbitrary bytes under a valid revision with no way to detect it.
6. Smaller gaps: content publication is not directory-synced and orphaned revisions are never reaped; Storage's Full-Residency session rule covers only open/read, not every session operation; catalog renames never converge between Devices; directory deletion leaves orphaned children; test transport and full-metadata export sit on public or browser-facing surfaces.

The SQL and KV contexts share the first problem's root cause — unchecked convenience entry points next to checked ones — even though their checked session protocols are structurally stronger. The browser SQL/KV bindings also treat an absent activity callback as approval.

## Solution

Make the safe behavior the only representable behavior, and reuse the existing checked KV session protocol instead of a parallel gossip implementation:

1. Require an explicit operation policy for every sync executor construction. Remove the allow-all default and the unused browser sync entry points. Require the browser activity/authorization callback in the filesystem and SQL/KV browser bindings rather than treating its absence as approval. The qualified native and WebSocket authorization behavior must not regress.
2. Replace full-state metadata gossip with the existing checked KV history session protocol (hello, selection, inventory, deltas, batched snapshots, configurable frame limits). Large File Systems then converge with bounded frames and incremental exchange, and Storage keeps its current per-frame, per-batch, and per-operation authorization model.
3. Validate File Entry metadata at import and isolate decode failures per entry, so one malformed entry cannot poison unrelated paths. Require a real peer identity for sync-capable browser handles instead of a placeholder default, and prove browser-authored metadata decodes on native Replicas.
4. Make directory Residency promotion fetch content per descendant File Entry, so Full promotion of a subtree works through one facade call.
5. Bind content integrity to Content Revisions as part of the protocol change: record a content digest with new revisions and verify it on publication, so corrupted or substituted provider bytes are rejected instead of retained.
6. Close the smaller gaps: fsync publication directories and reap orphaned revisions; apply one Residency rule to every remote session operation; make catalog rename convergence and non-empty directory deletion semantics explicit; remove test transport and unguarded metadata export from production surfaces.

The project is unreleased: break the sync protocol and persisted metadata schema freely. No migrations, compatibility shims, or parallel legacy paths.

## User Stories

1. As a User with two Devices, I want my File System to synchronize only with Devices that Storage authorizes, so that an unapproved peer cannot read or change my files.
2. As a User with two Devices, I want revocation or deselection to stop later synchronization when learned, so that a former peer loses access without promising remote erasure.
3. As a User, I want a File System with thousands of File Entries to synchronize successfully, so that my data is not silently stuck offline once metadata grows.
4. As a User, I want reconnects to exchange only what changed, so that synchronization stays cheap on slow links.
5. As a User, I want offline edits on both Devices to keep converging after the protocol change, so that neither Device becomes a permanent primary.
6. As a User, I want a malformed or foreign metadata entry to affect only its own path, so that one bad entry cannot make my whole File System unreadable.
7. As a User, I want content fetched from a provider to be verified against its File Entry metadata, so that corrupted or substituted bytes are rejected instead of retained.
8. As a User, I want to promote a whole directory subtree to Full Residency in one action, so that I can work offline with that subtree without fetching each file by hand.
9. As a User, I want Passthrough paths to stay read-only for remote sessions as well as local ones, so that Residency means the same thing at every boundary.
10. As a User, I want a Resource rename on one Device to appear on my other Devices, so that my File System catalog converges like its contents do.
11. As a User, I want directory deletion behavior to be explicit, so that I do not silently orphan File Entries I can no longer reach.
12. As a User, I want admitted writes to survive crashes without half-published content becoming visible, so that my files are either at the old revision or the new one.
13. As a browser User, I want my browser-authored File Entries to be readable by native Devices after sync, so that browser and native Replicas of one Resource interoperate.
14. As a browser User, I want sign-out or loss of authorization to stop filesystem sync immediately, so that an inactive session cannot keep exchanging my files.
15. As a browser User, I want the browser's peer identity to be a real key, so that my edits remain valid metadata on every Replica.
16. As an Application developer, I want it to be impossible to construct a sync executor without an explicit operation policy, so that forgetting authorization is a compile error rather than a silent allow-all.
17. As an Application developer, I want one obvious way to synchronize filesystem metadata, so that I do not choose between a checked protocol and an unchecked gossip convenience.
18. As an Application developer, I want the browser bindings to require my activity/authorization callback, so that an omitted callback fails loudly instead of approving everything.
19. As an Application developer, I want unused browser sync entry points removed, so that the public surface matches the supported, qualified paths.
20. As an Application developer, I want metadata sync to reuse the canonical KV history session protocol, so that filesystem sync inherits its batching, limits, and checked-apply behavior instead of reimplementing them.
21. As an Application developer, I want Storage-configured frame and batch limits to apply to filesystem sync, so that one tuning decision covers SQL, KV, and filesystem Resources.
22. As an Application developer, I want per-entry metadata decode errors reported with the failing path, so that I can repair data instead of debugging an opaque whole-scan failure.
23. As an Application developer, I want directory promotion to fetch each descendant File Entry's current Content Revision, so that Full Residency means all current content is locally retained after the call.
24. As an Application developer, I want the Residency rule for remote sessions defined in one layer, so that open, read, write, scan, and close cannot drift into different rules.
25. As an Application developer, I want content publication to fsync its containing directory, so that the documented durable Content Revision boundary holds across power loss.
26. As an Application developer, I want orphaned staged or published revisions reaped, so that failed operations do not leak storage forever.
27. As an Application developer, I want a recorded content-digest decision in File Entry metadata, so that integrity verification is part of the schema rather than an afterthought.
28. As an Application developer, I want test-only transport kept out of the production public API, so that an unauthenticated broadcast transport cannot be deployed by accident.
29. As a Storage operator, I want native Device approval, exact Selection tuples, and local-copy requirements to keep working unchanged, so that hardening does not regress the qualified native path.
30. As a Storage operator, I want WebSocket token rechecks, exact namespace checks, and mode-gated operations to keep working unchanged, so that hardening does not regress the qualified browser path.
31. As a Storage operator, I want mid-stream revocation to keep closing established sessions, so that learned denial still fences existing connections.
32. As a Storage operator, I want filesystem sync to use the same checked-apply model as SQL and KV, so that authorization and rollback semantics are uniform across Resource kinds.
33. As a maintainer, I want a compile-time guarantee that no default-allow operation policy exists, so that this failure class cannot return.
34. As a maintainer, I want browser SQL/KV bindings held to the same required-callback rule as filesystem, so that the shared root cause is fixed once across contexts.
35. As a maintainer, I want large-replica and malformed-entry regression tests, so that the protocol ceiling and metadata poisoning cannot regress silently.
36. As a maintainer, I want browser-to-native metadata decode coverage, so that cross-client interoperability is proven rather than inferred from same-type fixtures.
37. As a maintainer, I want current-support documentation updated to state the new protocol version and any changed qualification, so that implemented behavior and tested support stay distinct.
38. As a maintainer, I want obsolete gossip code and documentation deleted in the same change, so that no parallel legacy sync path survives.

## Implementation Decisions

- **Operation policy construction (file-system crate).** `metadata_sync` requires an `OperationControl` argument; `Default for OperationControl` is removed. The checked constructor is the only constructor. Cancellation, admission linearization, and admitted-write drain semantics stay as they are.
- **Browser surface (browser bindings and TypeScript wrapper).** The JavaScript-bridge `announce`, `fetch`, `pump`, and `sync` entry points are deleted; the ordered-frame methods (`exchange_metadata`, `fetch_file`, `fetch_file_from`, `serve_file`) remain the only browser sync API. Unguarded `export_snapshots` on the browser handle is removed with them. The TypeScript wrapper continues to expose only the ordered-frame API.
- **Browser callback requirement (filesystem and SQL/KV browser bindings).** The activity/authorization callback is required at every binding that currently accepts an optional one; absence is a construction error, not approval. Liveness-only callbacks remain valid inputs; the point is that the caller must supply the decision explicitly.
- **Peer identity (browser open).** Sync-capable browser handles require an explicit peer identity that is a real Ed25519 public key in the accepted encoding; the placeholder `"local"` default is not valid for handles that will synchronize. Purely local handles may keep an explicit local-only construction.
- **Metadata protocol (file-system crate, reusing the KV history session protocol).** `SyncMessage` full-state gossip is replaced by the checked KV history session protocol: hello/version negotiation, selection, inventory, delta changes, and batched snapshots with configurable limits. Storage applies the same narrowing configuration it uses for KV. The filesystem sync protocol version advances; old protocol peers are rejected, not negotiated down.
- **Authorization integration (storage-server).** The native per-connection decision (connected peer, allowlist, Device approval, exact Selection tuple, local copy, Full-Residency session rule) and the WebSocket token rechecks and mode gates are preserved and re-expressed through the checked protocol's per-frame and pre-apply hooks. No second authorization model is introduced.
- **Metadata validation (file-system crate).** Imported File Entry values are validated for filesystem invariants at the sync boundary where practical, and metadata scans isolate decode failures per entry instead of failing the whole scan. Errors name the failing path. Whole-replica operations keep working when unrelated entries are malformed.
- **Residency promotion (file-system crate).** Directory promotion iterates descendant File Entries, fetches each missing current Content Revision through the authorized provider path, then applies the rule. Single-file behavior is unchanged. Passthrough demotion keeps its current eviction semantics.
- **Content integrity (file-system crate, with the protocol change).** File Entry metadata records a content digest for new Content Revisions; publication verifies streamed bytes against that digest and rejects mismatches. Revision identity stays stable for existing local operations; there is no second revision mechanism.
- **Durability (native staged content).** Publication fsyncs the containing file-id directory after rename, matching the retirement marker's durability rule. Unreferenced staged and published revisions are reaped on open. The staged publish-then-metadata-commit order is unchanged.
- **Session Residency rule (storage-server).** One rule covers every remote session operation: directory open and scan expose metadata on either Residency; file open, read, and write require Full Residency; close is always permitted to release an admitted handle. Passthrough therefore remains metadata-only for remote content sessions, and the crate's local `require_full` behavior remains as the second layer. The intent of unrestricted `PublishContent` — explicit fetch may materialize content on a Passthrough Replica — is documented and tested.
- **Catalog and deletion semantics (file-system crate).** Live catalog entries gain a totally ordered revision value that changes on rename. Import keeps tombstone precedence and selects the greater live revision with a deterministic tie-break, so renames converge without wall-clock agreement. Directory deletion at the public facade rejects non-empty directories, matching the FUSE adapter; recursive deletion stays unsupported and explicit per-entry deletion remains the way to remove trees.
- **Public surface hygiene (file-system crate).** Test transport moves behind test-only visibility; production exports cover only authorized transport and session ports.
- **Compatibility.** Unreleased project: protocol and persisted-schema breaks are accepted in these changes. No migrations, dual implementations, or legacy protocol paths. Existing qualified native, WebSocket, and FUSE behavior is a regression constraint, not a rewrite target.

## Testing Decisions

Good tests assert external behavior through existing public seams: what a peer may do, what converges, what is rejected, and what survives faults. They do not assert private state, internal call counts, or implementation structure. No new test-harness crates; the fewest seams possible, at the highest existing level.

Seams, in order of preference:

1. **file-system public integration tests** (existing admission, file-system, ordered-frames, integrity, outbound, retirement suites). New coverage: construction without an explicit policy does not compile; denied import/export/session operations change nothing; large metadata sets converge within frame limits using incremental exchange; a malformed entry fails only its own path; directory promotion materializes descendant content; digest mismatches reject fetched content; staged/publication fault injection preserves the prior visible revision and reaps orphans.
2. **storage-server integration tests** (existing filesystem WebSocket, replication-selection, and transport suites). New coverage: native and WebSocket authorization behavior is unchanged under the new protocol; mid-stream revocation still fences established sessions; a replica larger than the old frame cap synchronizes; browser-authored metadata with hex Ed25519 peer ids decodes and lists on native Replicas; placeholder peer ids are rejected for sync-capable handles.
3. **Browser tests** (existing SDK Chromium browser tests and Logger sync specs). New coverage: an omitted activity/authorization callback fails construction for filesystem and SQL/KV; Storage filesystem upload/download and direct-peer sync behave as before through the ordered-frame API.
4. **FUSE Linux mount tests** (existing ignored suites, where the environment allows): no regression in mounted create/write/truncate/rename behavior after durability and Residency changes.

Validation follows `CONTRIBUTING.md`: focused tests during work, then the curated Rust sets (`just test`), Clippy, TypeScript filtered build/test/lint/typecheck for the wrapper and SDK, real-browser runs for browser changes, and real-owner tests for the protocol change. Unrun platforms and scenarios stay unqualified in documentation.

## Out of Scope

- Qualifying two-Device offline convergence or complete revocation/remote erasure as product claims; the existing non-goals stand.
- Passthrough FUSE mounts, automatic Full materialization on mounts, live kernel notifications, distributed locking, and complete POSIX behavior.
- Cross-User shares, folder ACLs, and Unix-style file grants.
- Rewriting Storage's native or WebSocket authorization model, Selection ownership, or replica lifecycle; their behavior is preserved.
- Direct-peer rendezvous, pairing, or signaling work; the direct-chain-sync feature owns that and consumes these boundaries.
- SQL/KV native protocol changes beyond the shared required-callback and unchecked-convenience cleanup.
- Publishing new packages or broadening platform support claims.

## Further Notes

- Supporting analysis with line-level evidence: `.tmp/fs-sync-boundary-review.md` (read-only review; no tests were run for it).
- Related tracker work: `.scratch/direct-chain-sync/` issues 10 and 12 consume filesystem native and browser direct sync; coordinate the protocol change with them so direct Chain sync lands on the new protocol rather than the deleted gossip path.
- Documentation duty: update current-support wording to name the new filesystem sync protocol version and any changed qualification; delete documentation made obsolete by removing the gossip path and the unused browser entry points.

## Comments

Implemented on `integration/filesystem-sync-boundaries` through `a1112f09`. The eight issues record focused checks and qualification limits. The final review fixes passed focused filesystem, KV, and Storage native and WebSocket tests, scoped Clippy, and a browser WASM build. Integration formatting and diff whitespace checks passed. Curated Rust and CRAP runs timed out; strict workspace Clippy reported existing lints. The review tip was not rerun in Chromium or on mounted FUSE. No broader qualification is claimed.
