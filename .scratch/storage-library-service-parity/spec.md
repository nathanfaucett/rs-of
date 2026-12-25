# Library Contract and Service Adapter Parity

Status: ready-for-agent

## Problem Statement

SQL, KV, and filesystem data need to work in both embedded applications and server processes. Today, embedded use works through project-specific persistence and synchronization facades, while service use has HTTP, gRPC, WebSocket, and transport-specific adapters.

Application and service callers need consistent transactions, lifecycle, recovery, synchronization, limits, and error behavior. The data libraries must not expose backend-specific engines or require callers to implement transport authorization.

This specification improves the public SQL, KV, and filesystem library contracts. It does not define Storage authorization, Resource catalogs, Device Selection, or application-specific policy. The owning service or application supplies identity, authorization, peer discovery, transport policy, and remote routing outside these libraries.

The current SQL facade supports embedded Redb and memory engines, browser IndexedDB, a remote gRPC client and server, and an independent PostgreSQL query adapter. The KV facade supports embedded Redb and memory engines, browser IndexedDB, and a remote gRPC client and server. The filesystem supports native directories, browser OPFS and IndexedDB metadata, and Redb-based metadata.

No complete service parity exists. PostgreSQL wire compatibility, libSQL-compatible storage, Redis-compatible KV behavior, S3-compatible object content, and durable server replay are not public storage contracts. Service claims must not imply that these protocols or backends are implemented.

## Solution

Define a public storage platform contract for SQL, KV, and filesystem use. Each library keeps a small application-facing interface for embedded and service use. Concrete engines, storage tables, browser stores, and network protocols remain implementation details.

The contract makes authorization, peer discovery, network framing, and server routing caller-owned. The libraries own data lifecycle, transactions, history validation, staged publication, reconciliation, limits, and recovery.

SQL can retain the canonical CRDT embedded and browser engines. PostgreSQL and libSQL are query adapters behind the SQL client contract unless an implementation also provides the required offline history contract. PostgreSQL protocol serving is a server adapter and does not change the SQL history model.

KV can retain its typed values, generations, tombstones, expiry, transactions, and history. Redis-compatible, HTTP, gRPC, and object-key protocols are server adapters. They do not become new KV data models.

The filesystem can retain paths, stable identities, metadata revisions, content revisions, residency, and reconciliation. Native filesystem storage and browser storage remain local implementations. S3-compatible object storage is an implementation option for content and is never the authoritative metadata store.

Use the public library facades at the highest practical seam. Do not test through Redb, IndexedDB, B-trees, Automerge internals, or staging structures.

## User Stories

1. As an embedded application developer, I want a stable SQL client and transaction interface, so that I can use an embedded database without depending on a storage engine.
2. As an embedded application developer, I want a stable KV client and transaction interface, so that I can persist typed values without depending on Redb or IndexedDB.
3. As an embedded application developer, I want a stable filesystem interface, so that I can operate local files without depending on native directories or browser storage.
4. As a browser application developer, I want complete SQL, KV, and filesystem operations to work in IndexedDB or OPFS, so that local-first applications work without a server.
5. As a browser application developer, I want browser persistence limits and unknown commit outcomes to be explicit, so that I do not mistake a timeout or lost response for rollback.
6. As a service developer, I want SQL reads and writes behind one client contract, so that embedded, gRPC, and PostgreSQL-compatible backends do not change application logic.
7. As a service developer, I want SQL transactions to keep one snapshot across operations, so that explicit transaction behavior is consistent across backends.
8. As a service developer, I want PostgreSQL-compatible SQL serving for existing clients, so that they can connect to an ofdb SQL service without changing client libraries.
9. As a service developer, I want libSQL-compatible storage to be usable as an adapter, so that local and server deployments can use it when its semantics match the public contract.
10. As a service developer, I want KV operations behind one client contract, so that embedded, gRPC, Redis-compatible, and HTTP deployments do not require separate application code.
11. As a service developer, I want Redis-compatible KV commands for a defined supported command subset, so that existing KV clients can use ofdb KV data when appropriate.
12. As a service developer, I want S3-compatible filesystem content storage, so that server replicas can retain content independently of local process storage.
13. As a sync operator, I want transport adapters to remain outside the data model, so that identity and authorization can be enforced by the service.
14. As a sync operator, I want a complete exchange to use snapshots and incremental history correctly, so that reconnect and offline recovery do not lose committed work.
15. As a sync operator, I want SQL, KV, and filesystem sessions to reject oversized or malformed work, so that untrusted peers cannot force unbounded memory use.
16. As a sync operator, I want earlier committed batches to survive a later interrupted exchange, so that a retry resumes safely instead of losing progress.
17. As a sync operator, I want publication receipts to survive a lost response, so that uncertain operations can be resolved by exact intent.
18. As a sync operator, I want native and browser deadlines to leave durable outcomes explicit, so that caller retries do not duplicate or misclassify commits.
19. As a service operator, I want server restart to retain or replay scheduled work, so that remote wakeups and interrupted sessions can recover.
20. As a service operator, I want server resource limits to cover decoded memory, frame size, session size, connection count, and request duration, so that public endpoints are suitable for untrusted access.
21. As a service operator, I want retirement and cleanup to be safe while handles remain open, so that resource removal does not corrupt active replicas.
22. As a service operator, I want stale staging and unreferenced content to be cleaned on reopen, so that repeated failures do not grow storage indefinitely.
23. As a filesystem operator, I want file content digests to verify every staged publication and fetch, so that corruption cannot become visible metadata.
24. As a filesystem operator, I want Full and Passthrough residency to remain explicit, so that metadata exchange never promises content availability.
25. As a filesystem operator, I want S3 content to be revision-bound, so that a fetched revision cannot replace another revision or omit digest validation.
26. As a service developer, I want SQL migrations to remain explicit, so that opening or serving never changes application schema silently.
27. As a service developer, I want storage errors to remain structured, so that callers do not parse human-readable backend messages.
28. As a service developer, I want supported protocol versions to be explicit and incompatible older protocols to fail closed, so that fallback does not silently use wrong history semantics.
29. As a library maintainer, I want lifecycle and synchronization behavior centralized in public facades, so that adapters do not duplicate persistence invariants.
30. As a library maintainer, I want a new backend to prove the public contract through focused tests, so that a service port cannot bypass transaction or history behavior.
31. As an application auditor, I want authorization checks to remain outside SQL, KV, and filesystem engines, so that a direct library call cannot inherit server identity assumptions.
32. As an application auditor, I want identity and authorization checks to remain in the owning application or service context, so that direct library use does not receive false server privileges.
33. As an application auditor, I want filesystem retirement and deletion semantics to remain separate, so that permanent retirement is not confused with ordinary path deletion.
34. As a browser application auditor, I want external browser writes and cross-tab updates to have a documented reconciliation path, so that stale local work cannot replace known remote history.
35. As a service auditor, I want lost commit responses to include an unknown outcome, so that callers do not claim success or rollback without evidence.
36. As a compatibility reviewer, I want each persisted format and wire protocol change to state whether migration, fallback, or a clean reset is required, so that unsupported formats fail clearly.

## Implementation Decisions

- Make the public SQL, KV, and filesystem facades the highest common seam. Callers use `Database` for lifecycle and synchronization, `Client` for SQL or KV operations, and the filesystem handle for paths, content, residency, and exchange.
- Keep engine types, B-trees, Redb tables, IndexedDB adapters, Automerge internals, and staging structures behind these facades.
- Keep SQL and KV as separate data models. They may share change subscriptions, values, synchronization primitives, and test support, but they must not share public data operations.
- Keep filesystem metadata and filesystem content as separate concerns. The filesystem owns metadata, revision identity, and digest validation. Content adapters provide local or object-store publication and fetch.
- Retain Redb, memory, and IndexedDB implementations as current first-party adapters. Do not remove their public behavior while adding new adapters.
- Treat PostgreSQL as two possible roles:
  - A query backend that exposes SQL statements, transactions, schema operations, and structured errors through the existing SQL client contract.
  - A wire-compatible server adapter that accepts PostgreSQL clients and maps only supported statements to a storage backend.
- Do not present PostgreSQL as CRDT history or offline synchronization unless it implements the complete SQL history contract. PostgreSQL can be a service query backend while ofdb CRDT SQL remains the canonical embedded and synchronization implementation.
- Treat libSQL as an optional storage or protocol adapter. Its implementation must prove transaction snapshots, lost commit outcomes, schema behavior, and no silent format fallback. No API compatibility promise is established until those checks pass.
- Treat Redis-compatible KV behavior as a server protocol subset. Document supported commands and data types. Do not imply Redis transaction, cluster, eviction, Lua, or replication compatibility beyond implemented behavior.
- Treat S3-compatible storage as an optional filesystem content adapter and not as metadata storage. It must be revision-bound, digest-checked, and bounded for uploads and downloads.
- Add HTTP object and KV adapters only when the public operations and error categories can be preserved. Do not expose provider-specific SDK objects through public interfaces.
- Keep service authorization and identity outside the data libraries. Admission, action checks, cancellation, peer selection, policy rechecks, and domain authorization remain caller responsibilities.
- Keep history synchronization explicit. A change subscription schedules work; it does not start a synchronization task or provide durable replay.
- Keep a transport interface small: ordered byte frames, bounded reads, send and receive operations, and an external cancellation or publication check.
- Keep per-session limits explicit: frame size, item count, decoded session size, deadline, and apply batch size. Transports must enforce read bounds before session buffering.
- Keep apply atomic at the established unit: SQL catalog and row batches, KV generation batches, and filesystem metadata and content revisions.
- Keep interrupted exchanges partially successful. Earlier complete batches remain committed. Retries use fresh transports and reconcile inventory again.
- Keep uncertain publication outcomes explicit. A lost response or deadline is unknown. Commit receipts confirm publication; retry requires exact intent rules.
- Keep retirement and cleanup ownership at `Database` or filesystem lifecycle interfaces. Callers must fence handles before removal and must not confuse retirement with ordinary deletion.
- Keep browser and native behavior honest. Browser snapshots may have O(database-size) I/O and memory cost. Browser persistence does not guarantee cross-tab or cross-worker observation. Native staging does not make unbounded SQL, KV, or filesystem work safe.
- Make public feature sets select capability without exposing implementation crates. Backend-specific methods can exist only when the capability is actually implemented and are not part of unrelated feature builds.
- Add service limits for SQL read and decode work, KV snapshot and frame work, and filesystem metadata and content work. Limits must be checked before allocation when possible and must not be inferred from output message text.
- Keep migration and protocol compatibility decisions explicit per public contract. A new persisted or wire format must be released only with a clean reset or a tested migration decision. No automatic fallback to legacy formats.
- Keep public errors structured and stable. Callers classify failures through error kinds, not message text.

## Testing Decisions

- Test public SQL, KV, and filesystem behavior through their embedded facades. Use in-memory and Redb as native embedded tests, IndexedDB and OPFS for browser tests, and public server adapters for service tests.
- Use one public contract test matrix with backend variants. A test passes only when transactions, scans, commits, rolls back, deadlines, and structured errors behave consistently for every adapter that claims support.
- Use existing SQL migration tests, transaction tests, read-limit tests, history session tests, and browser reconciliation tests as prior art.
- Use existing KV transaction tests, generation and tombstone tests, browser IndexedDB tests, and history exchange tests as prior art.
- Use existing filesystem publication, integrity, residency, catalog, cleanup, and browser WASM tests as prior art.
- Test PostgreSQL compatibility against a real disposable PostgreSQL client and server path. Verify transaction snapshots, failed commits, serialization conflicts, unsupported types, deadlines, and lost commit outcomes.
- Test libSQL compatibility against a real local and network instance only if the adapter claims it. Verify the same public transaction and persistence contract, including schema and migration behavior.
- Test Redis-compatible KV commands against real Redis clients. Verify only documented commands, data types, expiry, transactions, unsupported commands, and structured errors.
- Test S3-compatible filesystem content with a real or protocol-compatible object service. Verify revision separation, digest mismatch rejection, upload interruption, fetch interruption, retry, cleanup, and no secret exposure.
- Test service restart with active, interrupted, and uncertain exchanges. Verify earlier batches remain committed and retries do not duplicate them.
- Test publication uncertainty with a lost response, deadline expiry, duplicate compare, exact-tuple retry, and resolution. Verify receipts are persistent and terminal outcomes cannot be inferred from transport completion.
- Test the public HTTP, gRPC, WebSocket, and protocol adapters for limit enforcement: frame size, cumulative session size, read and write deadlines, connection count, and decoded memory.
- Test authorization and cancellation at the public service seam. Verify later read, send, receive, apply, and commit operations stop after policy invalidation.
- Test handle lifetime: retire an active resource, reopen an existing resource, remove abandoned staging, and retain permanent retirement markers. Verify no live owner is removed unsafely.
- Test browser publication: lost caller polling, issued commit completion, stale transaction rejection, cross-tab limitations, full snapshot cost, and clean reopen after interrupted publication.
- Test filesystem metadata and content separately. Metadata convergence must not prove content availability. Digest mismatch must not replace retained content or change metadata.
- Test FUSE and browser filesystem behavior through their public interfaces. Native FUSE tests cover only Linux and Full Residency. Browser tests cover Chromium only until a broader matrix exists.
- Test protocol version rejection. Older protocols must fail closed, not translate or fall back silently.
- Test persisted format decisions. A new format must pass clean-start tests and an explicit migration or rejection test. There must be no accidental compatibility shim.
- Test external browser writes and independent opens as gaps. Verify documented reconciliation instructions, broad recovery fallback, and no false local notification.

## Out of Scope

- A production-qualified PostgreSQL storage engine or PostgreSQL CRDT replication replacement.
- Automatic migration between every historical Redb, IndexedDB, KV, SQL, or filesystem format.
- Legacy protocol fallback or compatibility adapters for incompatible wire or persisted formats.
- Transparent multihop SQL, KV, or filesystem synchronization.
- Automatic peer discovery, durable mesh replay, or application transport policy.
- Server or library implementation of application-owned encryption or application validation.
- Redis features not defined in a supported command subset.
- Full SQL compatibility for every PostgreSQL dialect, extension, type, or planner feature.
- Full POSIX filesystem semantics, atomic replacement, recursive delete, and concurrent writer behavior outside the established FUSE and browser contracts.
- Guaranteed remote erasure or immediate revocation.
- Cross-browser durability guarantees not established by real browser tests.
- A new file or directory permission model.
- Application-specific object naming, lifecycle policy, or encryption keys.
- Server sharding or automatic cluster membership as part of the public storage contract.

## Further Notes

- The review showed that the current SQL and KV facades already provide strong embedded and remote client seams. The filesystem also has a strong public handle and exchange seam.
- The next implementation should deepen existing public facades rather than add a generic data abstraction that replaces SQL, KV, and filesystem semantics.
- The test seam for this spec is the public library interface plus a real protocol or persistence adapter. It is not the SQL engine, KV store, filesystem internals, or a mock that bypasses publication and recovery.
- PostgreSQL is likely to serve as a query compatibility and service deployment adapter. It should not be presented as an offline CRDT SQL engine.
- libSQL and S3 compatibility require a separate supported-capability decision before implementation. Their protocols may be useful, but they must not weaken the existing CRDT history or filesystem digest contracts.
- Existing local-first behavior, browser limitations, and service qualification limits remain important. This spec adds platform parity as a target only after public contract tests and real adapters qualify the behavior.
