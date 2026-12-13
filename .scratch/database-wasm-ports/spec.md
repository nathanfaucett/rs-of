# Separate SQL and KV WASM ports

Status: ready-for-agent

Work status: resolved

Advances [M4](../../docs/goal.md) by giving SQL and KV independently owned, tested browser contracts. It does not complete the M4 public-package support policy or change the M2/M3 synchronization workflows.

## Problem Statement

SQL and KV have separate public Rust facades, data models, and TypeScript wrappers, but their browser bindings share one `ofdb-wasm` crate. Both wrappers build that entire crate into separate package-local artifacts. They do not share a WASM runtime, yet each artifact exposes both SQL and KV interfaces.

This coupling has visible costs:

1. The packable SQL artifact exposes raw KV constructors and synchronization types even though its supported TypeScript interface is SQL-only.
2. SQL browser tests directly qualify raw KV behavior, while KV has its own wrapper and browser suite. A KV binding change can therefore require SQL packaging and test work.
3. SQL-only and KV-only builds cannot select their respective resource. The current feature set enables both.
4. Maintainers must understand SQL CRUD and migration bindings, KV CRUD bindings, two history transport adapters, and the complete SQL replica publication workflow in one port. The SQL publication workflow is the largest part, although the accepted architecture assigns that behavior specifically to the SQL WASM facade.
5. A mechanical split alone would leave misleading dependencies. The SQL binding uses KV's lossless tagged value codec even though both facades already share `ofdb-value`. Filesystem metadata also uses the Rust KV facade, so independent browser artifacts cannot mean a dependency-free or deduplicated system.

The desired outcome is resource-owned browser ports with small, explicit public interfaces, without moving synchronization policy into applications or changing persisted data and wire protocols.

## Solution

Replace the combined database WASM port with separate SQL-owned and KV-owned browser adapter crates. Make each TypeScript package build and expose only its own Resource kind.

Keep the existing deep behavior in its domain owner:

- SQL continues to own SQL history reconciliation, private staging, application validation, guarded publication, and recovery of uncertain publications behind its current TypeScript interface.
- KV continues to own KV history exchange, committed-change observation, transactions, expiry, and reconciliation behind its current TypeScript interface.
- The SDK continues to own identity, Resource resolution, authorization, transport adapters, wakeups, and scheduling. It does not absorb database reconciliation.
- The filesystem keeps its existing filesystem-owned WASM port and its Rust KV metadata implementation. It does not join a combined browser port.

Move the shared lossless tagged value codec from the KV facade to `ofdb-value`, preserving its exact external format. SQL and KV can then use the shared value owner without making the SQL browser port depend on the KV facade for serialization.

The project is unreleased. Break raw generated-module names, raw exports, and Rust codec re-exports without compatibility shims. Preserve SQL and KV persisted formats, SQL history protocol version 7, KV history protocol version 3, and supported TypeScript behavior unless a separate specification changes them.

## User Stories

1. As a maintainer, I want separate SQL and KV WASM ports, so that each Resource's browser interface has one clear owner.
2. As a maintainer, I want a SQL-only browser build, so that SQL packaging does not require KV binding code.
3. As a maintainer, I want a KV-only browser build, so that KV packaging does not require SQL binding code.
4. As a maintainer, I want SQL binding changes qualified through the SQL package, so that I do not need to edit unrelated KV tests.
5. As a maintainer, I want KV binding changes qualified through the KV package, so that I do not need to edit the SQL artifact suite.
6. As a maintainer, I want obsolete combined-port code deleted, so that there is no second public browser path to maintain.
7. As a maintainer, I want the shared tagged value codec owned by the shared value module, so that SQL does not import KV solely for serialization.
8. As a maintainer, I want the codec move to leave its representation unchanged, so that persisted values and application data remain compatible.
9. As a maintainer, I want the SQL port to retain replica staging and publication recovery, so that a packaging refactor does not weaken synchronization safety.
10. As a maintainer, I want the KV port to retain canonical history exchange and commit observation, so that a packaging refactor does not create a second synchronization implementation.
11. As a maintainer, I want filesystem ownership left unchanged, so that this work does not destabilize filesystem storage or synchronization.
12. As a maintainer, I want current documentation to name the new ports and qualification seams, so that build and test instructions match the source.
13. As an Application developer, I want `@ofsdk/sql` to expose only SQL through its raw generated-module entry point, so that KV does not appear to be part of the SQL contract.
14. As an Application developer, I want `@ofsdk/kv` to load only KV bindings, so that its generated interface matches its purpose.
15. As an Application developer, I want the existing SQL TypeScript CRUD and transaction methods to keep their signatures and behavior, so that the port split does not require application rewrites.
16. As an Application developer, I want the existing KV TypeScript CRUD, scan, expiry, and transaction methods to keep their signatures and behavior, so that the port split does not require application rewrites.
17. As an Application developer, I want SQL's lossless tagged values preserved exactly, so that integers, floating-point bits, blobs, UUIDs, text, and nested JSON do not change meaning.
18. As an Application developer, I want KV's JSON-serializable value interface kept separate from SQL's tagged value interface, so that the refactor does not invent a false shared data model.
19. As an Application developer, I want SQL migration behavior unchanged, so that schema initialization and migration error outcomes remain reliable.
20. As an Application developer, I want SQL direct and Storage replica synchronization to keep the same staging and validation callbacks, so that application validation stays at the existing seam.
21. As an Application developer, I want SQL publication recovery to retain its exact receipt and revision checks, so that an uncertain remote result cannot cause an unsafe replay.
22. As an Application developer, I want KV history synchronization to keep caller-owned ordered transports, so that transport and authorization remain outside the KV owner.
23. As an Application developer, I want SQL and KV activity checks preserved, so that cancellation and authorization fences are not weakened during code movement.
24. As an Application developer, I want the SDK's SQL and filesystem attachments unchanged, so that authentication and synchronization scheduling do not depend on the combined WASM crate.
25. As an Application developer, I want no new requirement to share SQL and KV handles across WASM instances, so that independent packages remain composable without a global runtime.
26. As a browser User, I want my SQL database to reopen with the same data after the port change, so that a build refactor does not delete or migrate my local work.
27. As a browser User, I want my KV store to reopen with the same data after the port change, so that a build refactor does not delete or migrate my local work.
28. As a browser User, I want offline SQL edits to merge as before, so that the packaging change does not alter convergence.
29. As a browser User, I want offline KV edits and deletions to merge as before, so that the packaging change does not alter convergence.
30. As a browser User, I want failed or cancelled synchronization to retain the documented committed progress and publication state, so that retry behavior remains understandable.
31. As a package consumer, I want the packed SQL artifact to contain the SQL wrapper, declarations, generated module, and WASM asset without raw KV exports, so that the installed interface matches the documented package.
32. As a package consumer, I want Window and dedicated Worker loading to keep working, so that the split does not narrow the supported browser realms.
33. As a build maintainer, I want SQL and KV WASM builds to have independent inputs and outputs, so that one Resource does not invalidate the other's artifact unnecessarily.
34. As a build maintainer, I want SQL's required linear-stack setting applied only to the SQL artifact, so that SQL-specific linker requirements do not become KV requirements.
35. As a build maintainer, I want locked and isolated browser dependency resolution preserved, so that browser feature unification does not leak into native workspace builds.
36. As a reviewer, I want real-browser and packed-consumer evidence for both packages, so that correctness is not inferred from Rust compilation or unit tests alone.

## Implementation Decisions

- **SQL browser adapter.** Create an SQL-owned WASM adapter crate that depends on the public `ofdb-sql` facade and shared implementation libraries only where required. Its generated interface contains SQL database, client, transaction, commit-watch, history, migration-support, transport, replica-peer, staging, publication, and recovery types. It exports no KV types.
- **KV browser adapter.** Create a KV-owned WASM adapter crate that depends on the public `ofdb-kv` facade and shared implementation libraries only where required. Its generated interface contains KV database, client, transaction, history transport and role, committed-change event, and subscription types. It exports no SQL types.
- **No combined public port.** Remove `ofdb-wasm` as a crate and public interface. A build-only workspace may share dependency locking or private build infrastructure, but it must not produce a combined cdylib or generated module. Do not retain aliases, wrapper crates, or dual generated artifacts for compatibility.
- **SQL synchronization ownership.** Move the existing SQL replica workflow with the SQL adapter without redesigning it. History exchange, private in-memory staging, application-supplied record policy and validation, pinned revisions, local commit fences, publication journaling, compare-publish receipts, uncertain-publication resolution, and direct-replica behavior remain SQL-owned. The SDK remains a transport and scheduling consumer.
- **KV synchronization ownership.** Move the existing KV history and committed-change bindings with the KV adapter without redesigning them. KV continues to use caller-supplied ordered frames and canonical KV history sessions. No Storage SQL WebSocket adaptation or automatic KV scheduler is added.
- **Shared value codec.** Move the lossless tagged `Value` and `JsonValue` JSON codec to `ofdb-value`, which already owns those types. Preserve all tags, payload representations, malformed-input rejection, integer and float precision, base64 handling, UUID normalization, and nested JSON behavior. Update SQL, KV, CLI, and test consumers to use that owner and remove the old KV re-exports rather than keeping parallel entry points. SQL CLI's separate shorthand is unchanged.
- **Private browser helpers.** Reuse `ofdb-platform`, `ofdb-sync`, and other existing owners for platform and change semantics. Resource-specific transport types stay with their port. Do not create a third public WASM module merely to share small JavaScript reflection helpers; any private sharing must not reunify the generated interfaces.
- **TypeScript SQL package.** Preserve the supported root and browser entry-point behavior, including CRUD, typed reads, explicit transactions, migrations, schema checks, commit watches, history sync, direct replicas, Storage replica sync, handle lifetime, error mapping, and retry after a failed WASM load. Change generated imports and declarations to the SQL-only module. The raw package export exposes only SQL.
- **TypeScript KV package.** Preserve the supported root and browser entry-point behavior, including plain JSON-serializable values, CRUD, scans, expiry, explicit transactions, history sync, and committed-change subscriptions. Change generated imports and declarations to the KV-only module. Do not adopt SQL's tagged value contract or add a raw SQL export.
- **Browser initialization.** Each package keeps its own package-local generated artifact and initialization cache. No global singleton, cross-package WASM instance, shared handle registry, or new `@ofsdk/db` facade is introduced. The SQL artifact retains its tested 16 MiB linear-stack setting; KV does not inherit SQL-specific linker flags.
- **SDK and filesystem.** Keep SDK dependencies and orchestration unchanged. Keep the filesystem's browser feature, thin filesystem WASM adapter, TypeScript wrapper, OPFS content storage, and KV metadata implementation unchanged. No combined SQL/KV/filesystem artifact is created.
- **Build and release wiring.** Update package build scripts, workspace membership or isolated browser workspaces, lockfiles, task inputs, frontend preparation, and CI so each package builds its own port with locked dependencies. A SQL build must not require a KV artifact, and a KV build must not require a SQL artifact. Preserve existing release versus development profile choices unless a separate build specification changes them.
- **Tests and documentation ownership.** Move raw KV coverage out of the SQL suite into the KV owner. Keep SQL qualification limited to SQL and KV qualification limited to KV. Update database and package documentation, generated-module names, rebuild commands, and qualification statements; delete combined-port guidance.
- **Compatibility.** Supported TypeScript behavior and persisted IndexedDB formats remain compatible. SQL history wire version 7 and KV history wire version 3 do not change. Raw generated-module paths and exports and Rust codec re-exports may break because the project is unreleased. No migrations, legacy module names, compatibility re-exports, or dual implementations.

## Testing Decisions

Good tests exercise observable behavior through existing public interfaces: package CRUD and transactions, persistence after reopen, history convergence, validation and publication outcomes, cancellation, error behavior, and installed-package loading. Public generated-module exports may be checked because they are part of the package interface. Tests must not assert private module layout, internal call counts, or the chosen file organization. No new test harness is needed.

Use these existing seams, from highest to lowest:

1. **Public TypeScript package browser suites.** Run the SQL and KV packages separately against real Chromium and IndexedDB. SQL coverage includes CRUD, lossless values, migrations, schema initialization, transaction outcomes, handle lifetime, commit wakeups, Window and Worker loading, history exchange, direct replica sync, staged validation, publication fencing, and uncertain-receipt recovery. KV coverage includes CRUD, scans, expiry, transactions, reopen, history convergence, deletion, cancellation, oversized frames, and committed-change events. Each suite also checks that its raw generated module exposes its own Resource and not the other.
2. **Packed SQL consumer.** Extend the existing offline tarball consumer qualification to prove that installed root, browser, declarations, and raw package entry points load the SQL-only artifact with its WASM asset. The packed raw interface must not expose KV constructors or synchronization types. Preserve the existing Vite build and repeated real-browser suite.
3. **Public Rust value and facade tests.** Test the moved codec through `ofdb-value`: every value kind round-trips losslessly, malformed tags and payloads fail, nested numeric precision survives, and text that resembles base64 remains text under the tagged contract. Run existing SQL and KV facade tests to detect accidental behavioral or feature-wiring changes. Do not add a second codec test implementation that duplicates the production codec.
4. **Affected SDK and application dependents.** Run existing SDK browser tests and Password Manager and Logger checks relevant to SQL and filesystem consumers. Their behavior should remain unchanged; this is regression qualification, not a new orchestration test seam. Run filesystem package build or browser checks when shared build wiring or the KV facade change affects them.
5. **Independent build checks.** Build each WASM port alone for `wasm32-unknown-unknown` with locked dependencies, then type-check its package without generating the other Resource's artifact. Record before-and-after artifact sizes when a baseline is available, but do not use an unmeasured size target as an acceptance criterion.

Final validation follows `CONTRIBUTING.md`: focused Rust and browser tests during implementation; curated Rust feature sets with `just test`; Clippy and CRAP checks appropriate to changed Rust crates; filtered TypeScript build, test, lint, and type check for SQL, KV, SDK, and affected dependents; the packed SQL consumer; and real-browser synchronization tests. Unit tests alone do not qualify browser behavior. Record any unrun browser, application, or platform scenario as unqualified.

## Out of Scope

- Moving SQL reconciliation, staging, validation, publication, or recovery into TypeScript or the SDK.
- Redesigning SQL or KV synchronization, changing their wire protocols, changing IndexedDB formats, or adding automatic durable replay.
- Adding signed-in Storage KV synchronization, adopting KV in an application, or publishing the KV package.
- Adding KV to the SDK or changing SQL and filesystem SDK attachments.
- Merging SQL's lossless tagged values with KV's plain JSON-serializable TypeScript values.
- Moving filesystem browser internals, changing filesystem metadata ownership, removing its Rust KV dependency, or qualifying broader filesystem synchronization.
- Creating one shared database TypeScript facade, one global WASM runtime, or cross-resource handles.
- Publishing new packages, expanding browser support claims, or promising artifact-size or startup-performance improvements without separate measurements.
- Authorization, callback-requirement, protocol, and security hardening owned by other specifications, except that this work must preserve those changes when present.

## Integration evidence and qualification limits

The separate ports and shared codec are integrated. Review fixes in `3e102ecd` update WASM cache inputs and packed SQL CI coverage. SQL passed 78 browser tests in each checkout and both packed-consumer runs passed. KV passed 20 browser tests. The SDK passed 29 browser tests on retry and 172 unit tests. See tickets 01–03 for focused results and limits.

Application and full native qualification remain incomplete: the Logger image check and both real-node app setups failed; Password Manager Vitest, `just test`, and `just crap` timed out. Full native facade suites and workspace Clippy were not run. Resolution does not qualify those checks or complete M4.

## Further Notes

- The preceding review was read-only. It did not build the ports, run browser tests, or measure WASM artifacts; size and performance effects remain hypotheses until qualified.
- Coordinate with `.scratch/filesystem-sync-boundaries/spec.md`, which also touches SQL/KV browser activity callbacks. This port split must not restore optional-approval behavior or revert that work if it lands first.
- Current SQL and KV TypeScript packages already instantiate separate package-local WASM modules. The split therefore formalizes existing runtime isolation rather than introducing it.
- The filesystem's separate crate must not be used as evidence that browser implementation is small: its browser storage and generated-binding implementation live primarily in the filesystem core crate. This specification does not force SQL and KV to adopt that internal arrangement.
