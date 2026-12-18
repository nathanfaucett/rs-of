Status: ready-for-agent
Work status: open

# Deep module interfaces

## Problem Statement

Application developers and service maintainers must learn implementation details to use several current interfaces. Security synchronization passes raw persistence handles across contexts. The IdP exposes repositories and key custody beside its service operations. SQL synchronization exposes many low-level workflow steps. Storage has duplicate client methods and inconsistent HTTP conventions. Filesystem attachment requires application-managed wakeups, unlike SQL attachment. The browser networking wrapper also constructs its mesh interface before its server exists.

These shapes reduce locality, let callers bypass owner invariants, and make contract changes more expensive than necessary.

## Solution

Refactor the current interfaces around caller goals while preserving domain behavior:

- Compose Installation security through owner-specific history adapters instead of raw cross-context database access.
- Hide IdP repositories and key stores behind explicit service and provisioning operations.
- Offer one goal-oriented SQL history-session interface for common synchronization, restore, publication, and recovery workflows.
- Keep one Storage operation for each goal across the HTTP contract, scoped client, and application SDK.
- Make filesystem attachment own local change notification, as SQL attachment already does.
- Delete dead and duplicate operations.
- Construct the browser mesh interface only with a live server.

The result should be fewer facts for callers to learn, fewer places to change for one behavior, and tests that use the same public interfaces as production callers.

## User Stories

1. As an application developer, I want one SQL attach operation, so that I do not need to coordinate identity, transport, staging, and local commit notification.
2. As an application developer, I want filesystem attachment to follow the same lifecycle model as SQL attachment, so that I can learn one synchronization contract.
3. As a Logger developer, I want attachment changes to trigger filesystem synchronization inside the SDK, so that the application does not need to forward database commit events manually.
4. As an application developer, I want one Storage method for each goal, so that I do not choose between duplicate names and handle types.
5. As an application developer, I want scoped Storage operations to retain cancellation and session-expiry protection, so that simplifying the client does not allow work from an obsolete login.
6. As an HTTP client consumer, I want consistent create and ensure conventions across Resource kinds, so that I can predict contract behavior.
7. As an IdP maintainer, I want repositories and key stores to be private implementation details, so that callers cannot bypass identity and signing invariants.
8. As a Node provisioning maintainer, I want explicit provisioning and signer operations, so that setup does not depend on direct repository and private-key access.
9. As a Management maintainer, I want Management to own its public policy-history projection, so that role and permission schema changes stay in Management.
10. As a Device maintainer, I want Device to own endpoint approval and revocation checks without hosting other contexts' persistence, so that context ownership remains clear.
11. As a security synchronization maintainer, I want one neutral Installation composition module, so that protocol coordination is separate from every owner's records.
12. As a security auditor, I want each owner to validate its public history before exchange, so that private credentials and signing material cannot cross the public synchronization seam.
13. As a Storage maintainer, I want a goal-oriented SQL history session, so that wire intent does not require manual selection of many low-level database operations.
14. As an `ofdb` maintainer, I want Resource authorization to remain outside persistence, so that the database does not acquire Installation policy responsibilities.
15. As an `ofdb` caller, I want common checked workflows separate from raw import, export, and staging operations, so that the safe path is also the simple path.
16. As an SDK maintainer, I want a scoped Storage adapter to own session checks directly, so that adding an operation does not require another handwritten forwarding method.
17. As a Device maintainer, I want unused cross-context and duplicate control-plane operations removed, so that the public interface shows only supported behavior.
18. As a networking application developer, I want `ready` to mean that endpoint and mesh operations are usable, so that the documented construction flow works.
19. As a test maintainer, I want tests to use public owner and application interfaces, so that refactors do not require tests of repositories, engines, frames, or private stages.
20. As a product owner, I want the interface refactor to preserve authentication, Resource ownership, Grants, Selection, Residency, Tombstones, and encryption behavior, so that user workflows do not change unexpectedly.
21. As a Node operator, I want existing persisted data and synchronization protocols to remain readable without migration, so that interface cleanup does not destroy or strand local state.
22. As a repository maintainer, I want generated HTTP clients and declarations updated from their canonical generators, so that callers see one current contract.
23. As a Password Manager developer, I want vault encryption and validation to remain in the application, so that simplified SDK interfaces never receive passwords or decrypted vault records.
24. As a repository maintainer, I want obsolete code and documentation deleted with each contract change, so that no parallel legacy interface remains.
25. As a product owner, I want the work delivered in independently verifiable steps, so that each completed seam provides value without a repository-wide big-bang rewrite.

## Implementation Decisions

### Contract and compatibility decision

- The project is unreleased. Breaking changes to public Rust, TypeScript, and HTTP interfaces are allowed.
- Do not add compatibility shims, aliases, legacy routes, migration layers, or dual implementations.
- Keep persisted database, catalog, history, and filesystem formats unchanged.
- Keep SQL, KV, filesystem, and security synchronization wire protocols and their versions unchanged. Move orchestration behind new interfaces rather than changing frames or history payloads.
- Ordinary Resource creation and ensure operations may change HTTP methods and paths. Regenerate OpenAPI documents and all affected clients in the same change.
- Standard OAuth 2.0 and OpenID Connect behavior remains unchanged.
- Preserve all domain authorization and local-first behavior unless a test identifies an existing defect. Fix such a defect at its owner with a focused test.

### Installation security composition

- Introduce a neutral Installation security composition module at the highest existing composition seam. It owns session coordination, not User, Management, Device, or Resource records.
- Give IdP, Management, and Device separate public-history adapters. Three real owner adapters justify this seam.
- Each owner defines and validates its public tables, columns, values, schema, and history. Management policy projections move out of IdP. Device projections remain in Device.
- Pass owner history capabilities to the composition module. Do not pass raw IdP, Management, or policy database handles between contexts.
- Device supplies endpoint binding, approval, revocation, and cancellation checks through a narrow port.
- The composition module coordinates the existing handshake and history exchange without learning owner persistence schemas.
- Tests may use existing local persistence stand-ins behind the owner adapters. Do not expose test-only repositories through the production interface.

### IdP interface

- Make OAuth service repositories, key service, and OAuth configuration private.
- Keep construction injection for real and test adapters, but do not expose those dependencies as public fields or crate-root conveniences.
- Put OAuth authorization, token, consent, identity administration, provisioning, and signer operations behind explicit caller-goal interfaces. Avoid creating one shallow trait for every repository.
- Replace provisioning's direct Client repository, key repository, private-key repository, and configuration access with explicit owner operations that preserve current setup and recovery checks.
- Narrow remote Management permission evaluation to the existing typed request-to-decision interface. Inject a narrow token-issuer capability instead of requiring the complete HTTP router state.
- Preserve key custody, setup retry, recovery, issuer validation, and revocation behavior.

### SQL history interface

- Keep `Client` as the query and explicit-transaction interface.
- Keep `Database` responsible for storage lifecycle and creation of query clients.
- Provide one history-session interface for common checked exchange, initial restore, first upload, compare/publication, receipt lookup, and recovery.
- The interface accepts caller-provided transport and authorization or cancellation checks. `ofdb` still does not acquire Users, Devices, Grants, Selection, or Resource policy.
- Hide routine staging, eligibility, revision, publication, and receipt sequencing inside the history-session implementation.
- Keep raw history import, export, inspection, and staging only where a real advanced caller requires them. Do not include them in the common caller interface by default.
- Storage maps its existing wire intents to this smaller interface while preserving read-only delivery, staged validation, publication receipts, and uncertain-outcome recovery.

### Storage and application SDK interfaces

- Keep one public name and one result shape for each Storage goal. Remove duplicate SQL listing methods and the older parallel filesystem handle family.
- Use collection `POST` for ordinary creation of SQL, KV, and filesystem Resources.
- Use `PUT` for idempotent ensure operations on every Resource kind. Keep creation-key and name-based routes distinct because their identity and conflict rules differ.
- Reuse common HTTP summary and detail schemas only where their fields and semantics are identical. Do not force SQL, KV, and filesystem data models into one persistence abstraction.
- Make one scoped Storage adapter own token exchange, session generation checks, cancellation, and connection adoption.
- Expose that adapter directly through the application SDK instead of repeating every method in a handwritten forwarding layer.
- Preserve explicit SQL token capabilities and the current server-side statement authorization. Do not infer permissions inside `ofdb`.
- Remove unused Device control-plane operations, including the duplicate read-only endpoint lookup and unused Storage Resource validation path.

### Filesystem attachment

- Expose browser filesystem metadata-change notification with the same logical semantics as native notification: coalesced wakeups, not durable replay; a lagged subscriber must reconcile again.
- Make high-level filesystem attachment subscribe to local changes, perform the initial exchange, and retain existing browser wakeup behavior.
- Remove the need for application code to call a returned `sync` method after ordinary local filesystem writes. Low-level direct synchronization may retain an explicit wake operation where it is still required.
- `detach` unsubscribes, cancels new work, and waits for admitted work before the application closes the filesystem.
- Preserve local content on detach, cancellation, sign-out, and failure. Do not add automatic remote deletion or new Residency behavior.

### Browser networking initialization

- Construct the mesh interface only after the server exists, or make it resolve the current server at operation time.
- Preserve the documented asynchronous readiness model unless a smaller contract is possible without another lifecycle state.
- All endpoint and mesh operations must reject consistently after close. Failed initialization must not leave a apparently ready mesh interface.
- Add a regression test at the public `Endpoint` interface. Do not fix only the documented example.

### Delivery sequence

- Start with dead-surface deletion and the networking initialization regression.
- Establish owner history adapters and move security composition before removing old cross-context access.
- Hide IdP internals while updating provisioning callers in the same step.
- Introduce the SQL history-session interface and migrate Storage callers before removing the old common workflow surface.
- Align HTTP contracts and generated clients, then simplify the scoped Storage and filesystem attachment interfaces.
- Delete obsolete tests and documentation in each step. Do not leave parallel legacy guidance.

## Testing Decisions

### Test-seam rule

Test observable behavior through the highest public seam used by production callers. Do not assert repository fields, engine internals, private staging state, generated implementation details, or frame sequencing unless the change is specifically a wire-protocol fix.

Use these existing or proposed seams:

- The neutral Installation security entrypoint for owner isolation and peer authorization.
- Public IdP service and provisioning interfaces for identity, signing, setup, and recovery.
- The public SQL history-session interface for persistence behavior, plus Storage WebSocket contracts for real authorization integration.
- Public generated Storage clients and `ApplicationSdk` for HTTP, session, and attachment behavior.
- The public browser `Endpoint` for networking initialization.

No new test-only production seam is needed. Owner history adapters have three production implementations. Other tests use existing in-memory persistence, real browser WASM, or real local service composition.

### Behavior coverage

- **Security:** prove IdP, Management, and Device export only their reviewed public history; private keys, password verifiers, local enrollment state, and unreviewed columns never cross the seam. Prove learned Device revocation denies later work and valid offline trusted state retains current behavior.
- **IdP:** run existing OAuth/OIDC, provisioning, restart, key rotation, signer verification, and recovery scenarios through the new public operations. Verify former direct-repository callers use the same checks.
- **SQL:** cover ordinary exchange, initial restore, first upload, compare publication, receipt recovery, stale revision rejection, cancellation, and partial committed progress through the history-session interface. Keep authorization integration tests at Storage's real WebSocket seam.
- **Storage HTTP:** verify generated contracts use one creation and ensure convention per Resource kind, with current namespace, Grant, and error behavior.
- **Scoped Storage:** verify sign-out, replacement login, disposal, cancellation, and socket adoption reject obsolete work just as the current forwarding layer does.
- **Filesystem attachment:** perform a local write without a caller-supplied manual wake and observe synchronization. Verify detach stops later work and waits for admitted work. Test both Storage and direct-peer attachment where their public contracts change.
- **Browser networking:** construct an `Endpoint`, await `ready`, register a mesh listener, and exercise a mesh operation using real browser WASM. Include close and failed-initialization behavior. A local construction regression does not qualify WAN behavior.
- **Regression preservation:** keep the existing encrypted Password Manager and Logger real-backend scenarios, including ciphertext checks, offline edits, restore, sharing, and sign-out.

### Prior art

Reuse the current security history and candidate tests, owner-boundary tests, OAuth and Node provisioning tests, SQL initial-merge and publication-receipt tests, Storage sync-authorization tests, SDK browser tests, filesystem browser tests, and real-backend Password Manager and Logger scenarios. Replace tests at removed shallow seams rather than layering another test suite over them.

### Acceptance checks

- Focused Rust tests for IdP, Management, Device, Storage, SQL, and the new Installation security composition module.
- `cargo fmt --all -- --check`, `just test`, `just clippy`, and `just crap` for final Rust validation.
- `just openapi-export`, `just openapi-generate`, and `pnpm sdk:build` after HTTP contract changes.
- `pnpm packages:prepare` before TypeScript dependent checks.
- Filtered `build`, `test`, `lint`, and `check` scripts for every changed package, followed by affected application checks.
- `pnpm check`, `pnpm lint`, and `pnpm test:browser` for final TypeScript and browser validation.
- Local unified composition and real-owner process tests for changed security or synchronization behavior.
- Record every unrun browser, native, WAN, multi-Device, or process qualification explicitly.

## Out of Scope

- Changing Installation, User, Application, Device, Resource, Grant, Selection, Replica, Residency, or Tombstone definitions.
- Moving Resource authorization into `ofdb`, `offs`, or `ofnet`.
- Persisted-format migrations, synchronization protocol version changes, or legacy protocol adapters.
- New Resource kinds, transparent multihop synchronization, durable replay, or automatic remote erasure.
- A unified SQL/KV/filesystem persistence or query abstraction.
- New OAuth/OIDC grant types or changes to standard protocol behavior.
- New password-manager, Logger, Management UI, deployment, or product features.
- New adapter seams with only one justified implementation.
- Publishing previously private TypeScript packages or expanding the supported browser and platform matrix.
- Claims of complete two-Device offline convergence, broader filesystem synchronization, complete revocation, or production password-manager qualification.

## Further Notes

- This specification advances M2 single-Node encrypted synchronization, M3 Device administration and offline use, and M4 explicit public client contracts. It does not mark those milestones complete.
- The review was static. No runtime tests were run and no source changes were made during the review.
- The browser networking initialization defect has no known in-repo consumers and affects a private package; this limits current product impact but not the need for a regression test.
- Preserve the existing deep seams: typed Management permission evaluation, SQL application attachment, and the small collection `StorageBackend` with embedded and WebSocket adapters.
- Interface cleanup does not change current support claims. Chromium-only browser qualification and all existing native, WAN, filesystem, revocation, and multi-Device limits remain until their own real scenarios pass.
- Generated contracts and WASM output must come from existing generators. This checkout remains canonical; do not edit or require sibling source trees.
