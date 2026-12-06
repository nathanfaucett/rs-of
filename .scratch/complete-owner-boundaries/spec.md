# Complete owner boundaries through a clean break

Status: ready-for-agent

Milestones: M2 — Single-Node encrypted synchronization; M3 — Two-Device offline use and administration.

## Problem Statement

The applications cannot present one coherent ownership model. Password Manager has a clear local encryption and synchronization path, but the platform below it still contains a single-User Device owner and transfer model, Device-owned Selection, internal persistence types in service interfaces, incomplete generated contracts, obsolete synchronization surfaces, and conflicting qualification claims.

A User needs one Installation in which approved Devices can hold authorized Replicas for multiple Users and Applications. An administrator needs one Storage-owned Selection contract. A product application needs one public client and persistence path. A maintainer needs current source, generated contracts, documentation, and tests to describe the same behavior.

The correction must be a clean break. Do not create a successor version, run old and new models together, migrate retained state, or retain compatibility adapters. Delete legacy behavior and unsupported interfaces. Refuse unsupported retained state without modifying it and require an explicit fresh root or reset.

## Solution

Establish one ownership model across applications, services, generated contracts, and core crates:

- IdP owns identity, credentials, Applications, OAuth Clients, grants, and signing trust.
- Management owns Roles, Permissions, Assignments, and administrative authorization.
- Device owns Installation-level Device records, Endpoint identity, approval, revocation, and Device configuration. A Device has no User owner.
- Storage owns Resource catalogs, Resource access, Selections, Replica placement, and Resource synchronization.
- `ofdb` owns SQL and KV persistence, transactions, history, staging, reconciliation, and guarded publication behind narrow public facades.
- `offs` owns filesystem paths, metadata, content, Residency mechanics, history, and reconciliation.
- `ofnet` owns Endpoint, pairing, allowlist, mesh, and byte-stream mechanics only.
- Password Manager owns vault encryption, keys, application data, validation, backup, and consent. Its local database and Storage creation key use one unversioned logical name.
- The management application orchestrates generated service contracts and does not implement domain ownership.
- The native host owns process lifecycle, verified local HTTPS, protected setup, trust consent, and reset. Storage owns the only native replication driver.

Use one current contract for each operation. Do not add versioned replacements, dual reads or writes, legacy fallbacks, migration paths, or compatibility shims.

## User Stories

1. As a Password Manager User, I want to create and unlock an encrypted vault without an account or network, so that local use remains independent of identity and Storage.
2. As a Password Manager User, I want one unversioned local database and Storage creation key, so that I do not need to understand historical vault formats.
3. As a Password Manager User, I want unsupported old vault data refused without modification, so that the application never silently migrates, deletes, or misreads my data.
4. As a Password Manager User, I want my master password and decrypted records to remain inside the application boundary, so that OIDC, the SDK, Storage, and synchronization transports never receive them.
5. As a Password Manager User, I want automatic synchronization after sign-in, so that I do not need manual attach, restore, merge, or publication controls.
6. As a Password Manager User, I want a fresh browser profile to restore my encrypted vault, so that I can unlock it with the existing master password.
7. As a Password Manager User, I want independent offline histories to merge without splitting encrypted envelopes, so that my vault remains valid after reconnection.
8. As a Password Manager User, I want signing out to stop synchronization without deleting local vaults, so that local access remains available.
9. As a Password Manager User, I want synchronization to work without Device Selection, so that browser synchronization does not depend on native Replica placement.
10. As a Password Manager User, I want clear qualification limits, so that local CRUD or an attached socket is not presented as proof of remote synchronization or production security.
11. As an Installation administrator, I want Devices to belong to the Installation rather than one User, so that one Device can serve several Users and Applications.
12. As an Installation administrator, I want to enroll, approve, rename, restrict, and revoke Devices through Device APIs, so that Device lifecycle has one owner.
13. As an Installation administrator, I want Device transfer and owner-cleanup behavior removed, so that revocation or administration never transfers Resource ownership.
14. As an Installation administrator, I want Management to authorize Device and Selection administration, so that permissions remain separate from Device and Resource records.
15. As a Resource owner, I want Storage to own Selection, so that Resource access and desired Replica placement use the same Resource catalog and namespace.
16. As a Resource owner, I want Selection to name an exact Resource and Device, so that no broad Device grant gives access to unrelated Resources.
17. As a Resource owner, I want to read current Selection state, so that I can distinguish desired placement from Replica readiness.
18. As a Resource owner, I want deselection to affect only the selected Device's local Replica, so that the logical Resource and other Replicas remain intact.
19. As a Resource owner, I want Device revocation to block later authorized replication when learned, so that revoked endpoints cannot continue new authorized work.
20. As a Resource owner, I want revocation to avoid promises of immediate global blocking or remote erasure, so that the security behavior remains accurate during partitions.
21. As a User sharing a Device with other Users, I want my Replicas isolated by User subject and Application, so that another User's Selection or cleanup cannot affect my data.
22. As an Application administrator, I want Users from multiple Applications to share one approved Device when policy permits, so that Application namespaces remain independent without requiring separate Devices.
23. As a native Node operator, I want two Devices to edit offline and converge after reconnection, so that native replication satisfies the north-star workflow.
24. As a native Node operator, I want retained trusted state to support offline authorization after restart, so that a central authority is not required for every operation.
25. As a native Node operator, I want one Storage replication runtime, so that no stale Tauri command or alternate SDK can bypass authorization and Selection.
26. As an application developer, I want generated clients to contain complete request and response schemas, so that I do not duplicate server contracts in UI code.
27. As an application developer, I want one explicit Storage resource API, so that I do not accidentally call a no-op or unfinished synchronization handle.
28. As an application developer, I want public SQL and KV facades to hide engines and Redb, so that my code depends only on supported Database and Client behavior.
29. As a service maintainer, I want shared physical persistence hidden behind an opaque facade-owned host, so that SQL, KV, and filesystem control state can share a Node without exposing engine internals.
30. As a service maintainer, I want each context to initialize and validate only its own schema, so that composition does not merge ownership.
31. As a service maintainer, I want obsolete crates, commands, adapters, routes, models, permissions, tests, and documentation deleted, so that there is no parallel legacy architecture.
32. As a service maintainer, I want dependency and public-API checks, so that internal engine types cannot return through another re-export.
33. As a test maintainer, I want acceptance through public applications and real owner compositions, so that tests prove User workflows instead of mounted routes or mocks.
34. As a release maintainer, I want documentation updated from actual passing checks, so that current support and qualification limits remain truthful.
35. As a new operator, I want unsupported retained state to fail with a clear fresh-root or reset requirement, so that startup never performs an implicit compatibility migration.

## Implementation Decisions

### Clean break and compatibility

- Make one atomic contract change across the affected services, clients, applications, tests, and documentation. Do not keep legacy behavior behind feature flags.
- Do not create a versioned successor API, database, vault format, SDK, or synchronization protocol.
- Keep the existing single SQL history and WebSocket protocols where their behavior already satisfies this specification. Do not add a successor protocol or compatibility negotiation for the deleted domain contracts.
- Do not migrate retained identity, Device, Selection, Resource, vault, backup, or policy data for this change.
- Refuse unsupported retained state before writing to it. Require an explicit fresh data root, browser reset, or new vault. Never silently erase old state.
- Remove one-time policy and vault upgrade operations. Fresh Installation setup grants the complete current Permission set directly.
- Delete legacy implementation, generated artifacts, tests, fixtures, and guidance in the same change. Do not leave deprecation notes that describe parallel behavior.

### Installation Device model

- Remove User ownership from Device records and authorization observations. A Device record contains Installation endpoint identity, approval state, configuration, and lifecycle metadata, not an owner subject.
- Remove Device transfer requests, transfer Permissions, transfer routes, transfer repositories, old-owner cleanup acknowledgements, pending owner cleanup, and owner activation.
- Remove singular Device-owner lookups from native replication. Resolve approved Device configuration and all authorized Selections without collapsing them to one User.
- Key Replica policy by Resource namespace, Resource kind, Resource ID, and Device. Cleanup for one namespace or Selection must not enumerate or remove another User's or Application's Replicas.
- Keep Device approval and endpoint key possession separate from OAuth identity, Management Permission, Resource access, and Selection.
- Keep Device revocation as a learned authorization fence. Do not add ownership transfer or remote-erasure behavior.

### Storage-owned Selection

- Move Selection records, invariants, read APIs, mutation APIs, history, and conflict handling from Device to Storage.
- Model Selection as the desired relationship between one Device and one exact `(User subject, Application, Resource kind, Resource ID)` tuple.
- Validate three independent inputs for Selection administration: the Management Permission, current Device approval and configuration, and Resource access for the exact namespace and Resource.
- Accept no namespace or Resource identity from peer handshake claims as authorization evidence. Each Node resolves current trusted Device, Management, and Storage state.
- Expose current desired Selection state through the generated Storage client. Keep desired Selection distinct from observed local-copy readiness and Residency.
- Remove Selection and restriction-directory responsibilities from Device APIs. Device continues to expose approval and Device configuration used by Storage.
- Make Storage the only authority that opens selected Replicas, reconciles Selection changes, retires deselected local copies, and authorizes native Resource exchange.
- Preserve browser SQL synchronization without Device Selection. Browser Resource access remains based on the verified Storage token and Resource catalog.

### Native replication and application composition

- Use the existing Storage replication runtime as the only native SQL, KV, and filesystem synchronization driver.
- Delete the inactive Tauri synchronization command and do not recreate its raw-token, target-URL, or alternate driver interface.
- Change architecture guidance to describe runtime-driven native replication through Storage. Do not claim that native synchronization requires a separate Tauri command.
- Keep native host IPC limited to lifecycle, verified local HTTPS, protected setup, trust consent, reset, and explicitly protected maintenance.
- Preserve independent remote HTTPS selection. Bundled and remote service composition must not share setup capabilities.
- The management application uses generated IdP, Management, Device, and Storage clients. It does not need the Password Manager SDK.
- The management application reads and writes Selection through Storage and shows desired state without presenting it as synchronization completion.

### Password Manager and browser synchronization

- Use `password-manager` as the only local database name and Storage creation key. A Storage Resource still represents the complete database, not one vault.
- Remove legacy versioned database discovery, legacy vault authentication migration, legacy backup import, and compatibility reset logic for retired formats.
- Accept one current vault and backup format under unversioned names. Reject unsupported input without changing it.
- Preserve local encrypted CRUD without identity. Continue using the public SQL browser facade and Application SDK; do not add another identity or synchronization model.
- Continue passing an open persistent Database, application record policy, and validation callback to the SDK. Never pass passwords, decrypted records, or decrypted keys.
- Keep application validation focused on schema, encrypted-envelope integrity, and vault relationships. Keep history staging, reconciliation, publication, and uncertain-publication recovery in SQL and WASM.
- Preserve SDK binding to issuer, Storage base, User subject, Application, OAuth Client, and login generation.
- Retain one current real Storage namespace and exact creation-key lookup. Do not probe or fall back to retired creation keys.
- Preserve local vault availability after sign-out and clear only the authenticated synchronization attachment.

### Public persistence facades

- Restrict service-facing SQL and KV APIs to facade-owned Database lifecycle, hosting, synchronization, Client queries, explicit transactions, and the DTOs or transport traits required by those operations.
- Remove concrete Engine, kernel, Automerge codec, Redb, raw B-tree, and backend storage re-exports from public service-facing surfaces.
- Replace exposed shared Redb handles with an opaque host capability owned by the public Database facades. The capability may support shared SQL, KV, and filesystem control state without revealing its implementation crate.
- Let services pass the opaque host through public facade signatures. Service code must not name or import its concrete backend type.
- Keep SQL and KV data models separate. Shared implementation libraries do not create a combined public data interface.
- Keep Storage authorization and Resource catalogs outside `ofdb`. Keep SQL history validation, staging, atomic apply, publication, and cleanup outside service transport adapters.
- Each domain context initializes and validates only its own schema through its own repository. Remove combined all-owner schema initialization and one-time upgrade paths.
- Unsupported persisted formats fail closed before mutation. This is initialization validation, not a migration mechanism.

### Generated contracts and clients

- Define complete OpenAPI response schemas for IdP Applications, consents, keys, and every other currently untyped owner response used by the applications.
- Regenerate Rust and TypeScript clients from the composed owner contracts. Do not hand-edit generated output.
- Remove manual UI copies of owner response wire schemas. Keep only UI input validation and presentation-specific types.
- Replace Device Selection contracts with Storage Selection contracts in OpenAPI and generated clients. Remove transfer and owner-cleanup schemas and operations.
- Remove the Management Storage-catalog upgrade operation and its UI. Initial administrator provisioning includes current catalog Permissions directly.
- Keep administrative Storage inventory distinct from User Resource access. It continues to require Management audience, Management Application identity, and Storage catalog Permission before using explicit namespace selectors.

### Delete obsolete and unfinished surfaces

- Delete the unused Rust Storage SDK crate and its alternate local-engine, HTTP, and synchronization composition.
- Delete the legacy TypeScript SQL database handle, its no-op synchronization method, and duplicate create/open convenience APIs. Retain one explicit Storage resource API consumed by the Application SDK.
- Delete unimplemented synchronization adapters and placeholder backends from the Storage collection package. The supported collection path remains remote filesystem CRUD, not offline local replication.
- Delete the inactive native synchronization source and obsolete native command registrations, types, tests, and documentation.
- Remove unused dependencies, features, exports, fixtures, generated declarations, lockfile entries, and build steps made obsolete by these deletions.
- Do not replace deleted surfaces with new abstractions unless an active public workflow requires them.

### Documentation and support claims

- Update the architecture, glossary, service designs, package documentation, application documentation, and contributor guidance to describe one current ownership model.
- Remove legacy migration status, transfer behavior, versioned vault guidance, stale native-command claims, and obsolete qualification statements after their behavior is deleted.
- Keep current behavior separate from any remaining target work. Do not mark M2 or M3 complete until the corresponding public acceptance checks pass on a clean checkout.
- Record test commands and qualification limits in CI evidence. Stable documentation must not link to tracker or temporary-analysis directories.

## Testing Decisions

### Primary acceptance seam

Use one primary behavioral seam: the public product workflows through Password Manager, the management application, generated clients, and real owner compositions started with fresh state.

Run browser and native variants of that seam. Do not add a new mocked domain interface, repository substitute, test-only synchronization engine, or direct service call solely to make the workflow pass.

Use focused public-facade and protocol tests only to support the primary acceptance seam. Dependency allowlists, public-API compile checks, OpenAPI generation checks, and generated-client build checks are contract checks, not additional behavioral seams.

### Password Manager real-backend acceptance

- Start the real owner composition with fresh state and complete setup through public operations.
- Create a vault with unique marker secrets and a unique master password. Synchronize through the real application and SDK.
- Read the remote SQL rows through authorized public Storage operations and inspect the isolated server persistence as supplementary evidence. Assert encrypted envelopes are present and neither plaintext markers nor the master password are stored remotely.
- Update secrets and prove the remote ciphertext changes through public reads. Do not use socket attachment or a sync-status notice as completion evidence.
- Restore into a clean browser profile, unlock with the existing password, and verify the saved records.
- Create independent offline histories, including edits and deletions, then reconnect them. Prove merged history, valid encrypted envelopes, and correct results in another clean profile.
- Run the complete browser scenario without creating Device Selection.
- Verify sign-out stops exchange, local vaults remain usable, and retry behavior does not create another Resource.
- Retain the real service-worker offline test as a separate existing offline delivery check.

### Native multi-User and multi-Application acceptance

- Create one Installation with multiple Users, Applications, and approved Devices.
- Select Resources for more than one User and Application onto the same Device. Prove authorized Replicas coexist and remain namespace-isolated.
- Disconnect two Devices, edit selected SQL Resources independently, reconnect through the real Storage and network adapters, and prove convergence.
- Restart Nodes and verify retained trusted state, Selection, Replica placement, and offline authorization behavior.
- Learn Device revocation during an active relationship and prove later sends, receives, and applies stop at the required fences.
- Deselect one Resource and prove only that Device-local Replica is retired. Prove the Resource, other Replicas, and other Users' and Applications' state remain intact.
- Verify Resource deletion, deselection, Residency, revocation, and Selection remain distinct outcomes.
- Assert deleted transfer, owner-cleanup, and Device Selection contracts are absent rather than merely denied.

### Contract and boundary checks

- Check service dependency graphs forbid direct engine, Redb, and internal B-tree dependencies. Transitive implementation dependencies inside `ofdb` remain allowed.
- Compile negative public-API fixtures proving concrete engine and backend types are unavailable from service-facing SQL and KV facades.
- Compile positive fixtures proving local and shared persistence, queries, transactions, synchronization, and filesystem control state work through the public facades without naming backend types.
- Verify generated OpenAPI contains complete response schemas and no deleted Selection, transfer, owner-cleanup, or upgrade operations.
- Build all affected generated clients and application dependents after regeneration.
- Run focused SQL, KV, filesystem, Storage, Device, Management, and IdP tests for changed behavior. Delete tests of removed legacy behavior instead of preserving it.
- Run the affected TypeScript build, test, lint, and type checks, followed by dependent packages.
- Run the appropriate Rust feature-powerset, Clippy, and CRAP checks because this changes public contracts and feature-gated persistence paths.
- Run real owner-composition and system process tests. Unit tests alone are insufficient.

### Acceptance checks

- All Password Manager real-backend checks pass on a clean checkout with fresh state.
- All native multi-User, multi-Application, offline convergence, revocation, deselection, and restart checks pass through public contracts.
- No service imports or publicly re-exports internal engine or Redb types.
- No application manually duplicates an owner response schema that belongs in OpenAPI.
- No Device transfer, User-owned Device, old-owner cleanup, Device-owned Selection, one-time policy upgrade, or versioned vault compatibility behavior remains.
- No inactive native sync command, unused Rust Storage SDK, no-op TypeScript synchronization method, or placeholder synchronization backend remains.
- Password Manager uses only the unversioned `password-manager` logical database and creation key.
- Unsupported retained state is refused without modification, and no migration or compatibility path runs.
- Current documentation matches the implementation and names only checks that actually passed.
- M2 and M3 support claims are updated only from the real public acceptance results.

### Prior art

Reuse the existing owner-boundary, owner-composition, native API qualification, Storage synchronization, SQL browser, Password Manager offline browser, and system process suites. Extend the highest applicable suite rather than creating parallel fixtures or mock contracts.

## Out of Scope

- Production-qualified password-manager security, broad password-manager features, or qualification on every browser.
- Reading, migrating, transforming, or preserving compatibility with retained legacy data or wire contracts.
- A versioned successor API, coexistence window, compatibility adapter, dual model, feature-flagged legacy path, or deprecation period.
- Automatic deletion of unsupported User data. Users must explicitly choose a fresh root, reset, or new vault.
- Cross-User shares, folder ACLs, Unix-style grants, or Device-owned Resources.
- Immediate global revocation, guaranteed remote erasure, or Resource ownership transfer.
- Durable replay, transparent multihop synchronization, automatic bidirectional real-time delivery, or cross-tab commit notification beyond current contracts.
- Broad KV, Passthrough filesystem, FUSE, desktop-platform, or WAN qualification beyond the scenarios required here.
- npm publication or support policies for packages not used by these workflows.
- A second SDK, synchronization engine, native replication driver, or application identity model.

## Further Notes

This specification deliberately changes public APIs, persisted-state support, and deployment expectations. It requires fresh state and provides no backward compatibility.

Do not split the work into a compatibility-first implementation followed by cleanup. Implement the ownership change and deletion together so that intermediate builds do not expose two domain models.

Implementation issues may decompose the work by owning context, but the final acceptance gate is the integrated public workflow. A successful build, mounted route, generated client, attached socket, or unit-test suite alone does not complete this specification.
