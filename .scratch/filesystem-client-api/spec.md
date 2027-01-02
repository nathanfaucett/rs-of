# Independent File System Database and Client API

Status: ready-for-agent

Work status: resolved

Milestone: [Additional resource and client support](../../docs/goal.md#m4--additional-resource-and-client-support)

## Problem Statement

The File System developer API combines storage lifecycle, path operations, synchronization, Residency, and content transfer in one handle. SQL and KV use separate control and query handles: `Database` owns storage lifecycle and synchronization, while `Client` owns reads, writes, transactions, and scans.

The combined File System handle makes independent embedded use harder to understand and makes remote operation, browser embedding, native embedding, SDK synchronization, and core persistence compete through one interface. It also makes the SDK wrapper expose transport details that belong in persistence and synchronization adapters.

The SDK should remain an orchestration wrapper around independent SQL, KV, and File System libraries. It should not require application developers to manage peer or Storage protocol details.

## Solution

Split the File System public library into two explicit responsibilities:

1. `FileSystem` is the embedded or remote handle. It opens or connects to a root, creates operation clients, owns lifecycle and synchronization, and exposes ordered metadata and content sync.
2. `FileClient` is the operation handle. It owns path operations, metadata reads, content reads and writes, directory scans, and explicit mutation transactions. The client does not know whether its `FileSystem` is embedded or remote.

The synchronization session is owned by `FileSystem`, like SQL and KV history sessions are owned by `Database`. It is not a separate top-level developer API. The caller supplies a bounded transport and admission check, while `FileSystem` owns metadata exchange, content transfer, revision progress, and publication.

Residency remains a policy of the File System root. It does not belong in the operation or transport protocol.

The SDK calls these independent interfaces to implement direct sync and signed-in Storage sync. Application developers receive one SDK attachment interface and do not need to implement metadata or content protocol details.

This is a public API clean cutover. The project is unreleased. Remove obsolete combined API methods instead of retaining compatibility shims or dual implementations. Persistence formats and the owned synchronization protocol keep their existing version 1 values. No migration or compatibility reader is required for this API-only change.

## User Stories

1. As an application developer, I want to open a persistent or in-memory File System without configuring a peer or sync transport.
2. As an application developer, I want to create a `FileClient` and use the same path operations across multiple client handles.
3. As an application developer, I want independent embedded and remote `FileClient` implementations to expose the same operation contract.
4. As an application developer, I want an SDK attachment to own peer discovery, authorization, scheduling, retries, and status.
5. As an application developer, I want direct and signed-in sync to reuse an open File System and open clients.
6. As an application developer, I want to close or replace a sync session without closing the local root or operation client.
7. As an application developer, I want to read, write, scan, rename, delete, or retire paths through one operation handle.
8. As an application developer, I want explicit mutations that pin one root revision and commit or roll back as one operation.
9. As an application developer, I want a remote operation deadline without changing embedded operation behavior.
10. As an application developer, I want operation errors to use stable error kinds instead of transport message parsing.
11. As an application developer, I want to detect local metadata changes with a root-level subscription without receiving path or revision events.
12. As an application developer, I want sync to wake on local metadata and content changes, then refresh application views once a live round ends.
13. As a native application developer, I want Full and Passthrough Residency to remain root policy rather than remote operation arguments.
14. As a browser application developer, I want local-only roots and synchronizing roots to share the same `FileClient` operation contract.
15. As a browser application developer, I want exclusive root ownership to remain visible at control-handle and client lifecycle boundaries.
16. As a browser application developer, I want concurrent opens of the same root to share or reject consistently instead of racing storage handles.
17. As a browser application developer, I want WASM and native operation handles to have equivalent lifecycle semantics.
18. As a Storage application developer, I want the SDK to attach one open File System to one exact Resource and scope.
19. As a direct-sync application developer, I want the SDK to attach the same open File System to approved peers and exact sync scopes.
20. As a Storage operator, I want sync to validate Resource access and exact scope before metadata apply or content publication.
21. As a Storage operator, I want metadata and content sessions to enforce the existing checksum and revision rules independently.
22. As a Storage operator, I want a failed or interrupted sync session to leave earlier committed batches committed and permit a later reconciliation.
23. As a User, I want local work to remain available while sync is idle, blocked, disconnected, or failed.
24. As a User, I want missing content to remain identifiable and readable only after a valid synchronized revision is available.
25. As a User, I want directory conflicts, retirement markers, and conflict-file paths to remain File System ownership.
26. As a User, I want changing a File System root to reject stale clients and stale sync sessions after retirement or close.
27. As a library maintainer, I want transport implementations to depend on bounded `FileSystem` sync operations rather than a broad application SDK API.
28. As a library maintainer, I want one public conformance contract for embedded Rust, browser WASM, and remote operation adapters.
29. As a library maintainer, I want obsolete combined operation and sync methods removed from declarations and generated WASM bindings.
30. As a library maintainer, I want SDK, Rustdoc, TypeScript declarations, and browser tests to describe the same API behavior.

## Implementation Decisions

### 1. Make `FileSystem` the embedded-or-remote handle

- Make `FileSystem` the owning handle for open or remote connect, close or disconnect, retirement, lifecycle, local change subscriptions, and synchronization.
- Add embedded persistent and local-only open paths to `FileSystem`.
- Add remote connection entry points that return the same `FileSystem` operation and sync contract.
- Keep embedded and remote calls behind one public handle shape where practical. `FileClient` must not expose backend or transport differences.
- A synchronizing root requires the same stable peer identity rules as today. A local-only root remains local-only.
- Keep exclusive root ownership and closed-handle behavior at the control handle and every derived client.
- Stop new calls at close while allowing admitted calls to settle. Reject stale clients after close.
- Keep the SDK independent of root storage implementation details.

### 2. Add a `FileClient` operation handle

- Add `FileSystem.client()` to create an operation handle over the open root.
- Move path metadata, content, directory, scan, residency, lifecycle, and mutation operations behind `FileClient` where operation semantics belong.
- Return an independent operation handle. Closing one handle must not remove another handle that still owns the root.
- Keep `FileSystem` root-level policy and lifecycle separate from `FileClient` path operations.
- Give `FileClient` explicit transaction support. A transaction pins one root revision, stages mutations, and commits or rolls back atomically.
- Keep read and mutation behavior identical across native, browser, embedded, and remote implementations.
- Define an operation deadline without changing the local storage format or wire protocol.
- Use stable error kinds for validation, rejection, denial, unsupported operations, limits, and storage failures.

### 3. Keep synchronization on `FileSystem`

- Expose metadata exchange and content fetch or serve as `FileSystem` synchronization operations.
- Keep transport discovery, peer selection, Room membership, OAuth, authorization policy, scheduling, and retries outside the core library.
- The caller supplies an authorized peer or Resource scope and a bounded ordered transport.
- Synchronization requires an admission check before metadata apply or content publication.
- Preserve each peer's metadata progress and content cursor inside `FileSystem`.
- Interrupting a session can leave earlier complete batches committed. A later session must converge without replaying completed work.
- Sync errors are distinct from operation errors and carry terminal or retryable semantics.

### 4. Keep Residency in the control boundary

- Expose root and subtree Residency policy through `FileSystem`, not `FileClient` writes or remote CRUD operations.
- Keep Full and Passthrough behavior explicit:
  - Full retains metadata and current content locally.
  - Passthrough retains metadata and reads content through an authorized Full provider.
- `FileClient.read()` reports unavailable content locally. It does not silently start remote sync or hide fetch policy.
- The SDK or application decides when to run a sync session or fetch missing content.

### 5. Keep SDK and core ownership separate

- Delete SDK transport implementation code from the core File System library.
- Let direct sync call `FileSystem` synchronization operations with approved SDK peer connections and exact scopes.
- Let signed-in Storage call `FileSystem` synchronization operations with authorized Storage sessions and Resource identities.
- Let the SDK own scheduling, wakeups, status, retries, and attachment lifetime.
- Keep SDK attachments above the independent File System contracts:
  - SQL attachment uses SQL `Database` and `Client`.
  - KV attachment uses KV `Database` and `Client`.
  - File System attachment uses `FileSystem` and `FileClient`.
- SDK attachment close must detach sync before it closes the derived operation client or control handle.

### 6. Clean cutover of public declarations

- Replace obsolete combined browser and Rust public APIs directly.
- Remove superseded methods and broad-only wrappers instead of marking them deprecated.
- Generate TypeScript declarations and WASM exports from the actual Rust API or wrapper contract.
- Keep Rustdoc, browser README, package index, and SDK integration documentation aligned with the same terms.
- Do not add protocol or persistence format versions.
- Do not add compatibility shims for old API method names or old development stores.

## Testing Decisions

Use the public Rust facade and public browser package as the primary conformance seam. Reuse native File System integration tests and browser WASM tests for external behavior. Test the SDK as one higher integration consumer, not as the owner of core API behavior.

Good tests exercise observable lifecycle and operation behavior rather than implementation fields or internal handles:

| Scenario                           | Acceptance                                                                                                                                                                                                        |
| ---------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Embedded open and client lifecycle | Opening a root creates one usable control handle and derived clients. Closing a client leaves unrelated clients usable. Closing the control handle rejects stale clients and new calls.                           |
| Embedded path operations           | One client creates directories and files, reads and writes content, scans pages, renames and deletes paths, and preserves revision behavior.                                                                      |
| Operation transaction              | A transaction pins one revision, stages multiple mutations, commits atomically, and rolls back staged mutations on rollback or failure.                                                                           |
| Independent client handles         | Two clients share the same local state and publish local metadata changes. A stale client is rejected after root close or retirement.                                                                             |
| Native and browser parity          | Equivalent mutations produce the same entries, revisions, directories, tombstones, and operation errors on supported native and browser backends.                                                                 |
| Remote operation contract          | An embedded and remote adapter implement the same public operations and expose the same stable error categories. A deadline changes only waiting behavior and never proves an uncertain mutation was rolled back. |
| Metadata and content separation    | Metadata exchange can advertise a revision before content exists. `read()` fails for missing content, and a valid fetch makes the exact revision available.                                                       |
| Admission and authorization        | A sync session cannot apply metadata or publish content after admission is lost. Storage and peer callers authorize scope before session publication.                                                             |
| Interrupted sync                   | Interrupted metadata, content upload, content download, and final receipt can leave earlier batches committed. A fresh session converges and does not restore deleted data.                                       |
| Residency                          | Root or subtree promotion retains bytes; Passthrough metadata remains readable when bytes are missing; no operation silently changes Residency.                                                                   |
| Directory conflicts                | Concurrent directory and file states keep one navigable view and preserve the `.offs-conflict` rule when both arrive.                                                                                             |
| Retirement                         | Retiring an immutable path records a permanent marker. Ordinary delete permits reuse. Retirement remains effective after sync.                                                                                    |
| Exclusive browser root             | Concurrent opens share or reject the root consistently. A reload does not exceed the exclusive Web Lock contract.                                                                                                 |
| SDK direct sync                    | One SDK attachment exchanges metadata and content on approved direct peers and reports status without exposing peer protocol frames to the application.                                                           |
| SDK Storage sync                   | One SDK attachment maps to one exact Storage Resource, validates authorization, and detaches before the local root closes.                                                                                        |
| Public declarations                | Rustdoc, generated browser declarations, and wrapper exports expose `FileSystem` and `FileClient` with no obsolete combined operation methods.                                                                    |
| Cost                               | Routine metadata sync reads only the required ranges. Missing content sync transfers only the current revisions. Directory and metadata operations do not read all file bytes.                                    |

Run focused native and browser tests before package-wide tests. Use low limits for boundary tests and production limits for final browser and native conformance tests.

## Out of Scope

- Transport discovery, signaling, Room management, WebRTC, Iroh, and retry scheduling.
- OAuth identity, token renewal, and Storage Resource authorization.
- Application data formats, encryption, consent, and domain validation.
- A new remote wire protocol or server endpoint.
- A new persistence format or protocol version.
- Automatic remote fetch from a local read.
- Folder ACLs or Unix-style grants.
- Global transaction atomicity across multiple stores or an entire sync session.
- Tombstone expiry or cleanup that requires evidence from every offline peer.
- Compatibility shims or migration readers for old public API names.
- TURN relay or delivery to an offline direct-sync peer.

## Further Notes

SQL and KV establish the pattern: `Database` owns storage lifecycle and synchronization, while `Client` owns reads, writes, and transactions. The File System should use the same pattern while preserving the domain-specific names `FileSystem` and `FileClient`.

`FileSystem` is the owning embedded-or-remote handle. `FileClient` is independent from transport and SDK policy. Synchronization is owned by `FileSystem` and remains independent from peer discovery and scheduling.

The SDK owns direct sync and signed-in Storage orchestration. It can compose the core handles but must not replace or hide their public contracts.

## Comments

Implemented on `feat/implement-filesystem-client-api`. See [ticket 01](issues/01-filesystem-database-and-client-api.md) for validation and limits.
