# Persistence library DX: KV, SQL, File System, and SDK composition

Status: ready-for-agent

Work status: resolved

Advances milestone M4 in `docs/goal.md` (supported, tested public contracts for resource and client packages). Does not change the M2/M3 qualification claims in `README.md`.

## Problem Statement

The KV, SQL, and File System libraries are hard to consume correctly, both as Rust dependencies and as TypeScript packages, and the application SDK is harder to build and extend than it should be:

- A consumed KV browser transaction panics inside WASM instead of returning a typed error, so an ordinary application mistake surfaces as a Rust panic rather than a catchable failure.
- The SQL TypeScript README documents methods that do not exist, so the first example a new consumer copies does not match the real API.
- The three TypeScript wrappers use different naming, lifetime, deadline, role, transport, and error conventions, so an application using more than one resource kind must learn three vocabularies, and the SDK must translate each one.
- Synchronization is intentionally available at several levels (Rust facade, WASM/TypeScript wrapper, SDK, application) over generic caller-supplied transport, but nothing documents which level owns which responsibility. The SQL facade alone exposes many similarly named history, restore, and publication operations with no map to navigate them.
- Browser File System capabilities diverge from native ones without a documented per-environment contract, and its TypeScript wrapper hand-maintains a duplicate of the generated WASM interface, so parity is checked by nothing.
- Rust feature flags are numerous and interdependent, with no capability table and no quickstart examples for KV or File System, so first-time consumers must read build configuration to discover the API.
- TypeScript errors discard the structured error categories the Rust facades expose, so applications cannot branch on failure category without parsing messages.

## Solution

Make the libraries predictable at each level they are used, without changing engines, wire protocols, or persisted formats:

1. Fix correctness and documentation truth first: typed errors for consumed KV transactions, SQL documentation that matches the shipped API, and an explicit per-environment File System operation contract.
2. Normalize the three TypeScript wrappers onto one shared set of conventions (naming, close/lifetime, deadlines, sync roles, transport shape, admission callback, value-type naming, error categories), reusing the existing handle-lifetime pattern and generated WASM declarations.
3. Document the synchronization levels and ownership boundaries so a developer can choose the correct level and entry point, with recipes that show the same exchange at each level and the application bootstrap pattern the two reference applications already use.
4. Add Rust consumer documentation: per-feature capability tables and minimal quickstart examples for KV and File System.

All work stays in facades, WASM bindings, TypeScript wrappers, examples, and documentation. Synchronization remains layered and transport-generic; no new abstraction package is introduced.

## User Stories

1. As an application developer, I want a consumed KV transaction to reject with a typed error, so that a commit/rollback ordering mistake does not panic the WASM module.
2. As an application developer, I want the same consumed-transaction behavior in KV and SQL, so that I can handle both with one error-handling pattern.
3. As a TypeScript consumer, I want the SQL README examples to compile against the shipped package, so that my first integration attempt works.
4. As a TypeScript consumer, I want one documented query call shape for SQL, so that I do not have to guess between aliases that may or may not exist.
5. As a TypeScript consumer, I want camelCase method names in all three wrappers, so that the packages feel like one family.
6. As an application developer using SQL and KV together, I want one close/dispose contract per handle kind, so that cleanup code is uniform and I do not leak handles in one package while freeing them in another.
7. As an application developer, I want one deadline argument type across wrappers, so that I do not mix `bigint` and `number` for the same concept.
8. As an application developer, I want one sync-role representation across KV, SQL, and File System, so that peer setup code is reusable.
9. As an application developer, I want one transport interface shape and one admission-callback name across resource kinds, so that an approved peer connection satisfies every resource binding without per-resource glue.
10. As an SDK maintainer, I want the wrappers to share conventions, so that new SDK adapters do not each require bespoke translation of names, roles, and lifetimes.
11. As a TypeScript consumer, I want SQL and KV value types to be distinguishable by name, so that I do not accidentally pass a tagged SQL cell where a plain JSON KV value is expected.
12. As a TypeScript consumer, I want structured error categories that match the Rust facades, so that I can distinguish validation, rejection, unsupported operations, limits, and storage failures in application logic.
13. As a File System wrapper maintainer, I want the wrapper to import generated WASM declarations, so that interface drift fails type checking instead of reaching runtime.
14. As an application developer, I want File System truncate and local content length available in the browser where the browser file API permits, so that browser applications are not artificially limited relative to the environment.
15. As an application developer, I want a documented per-environment File System operation matrix, so that I know which operations exist natively and in the browser and why.
16. As a library consumer, I want a documented map of synchronization levels (Rust facade, TypeScript wrapper, SDK, application) and their responsibilities, so that I integrate at the level I actually need.
17. As a library consumer, I want the SQL facade's history, restore, and publication operations grouped by purpose in its API documentation, so that I can find the right operation without reading source.
18. As an SDK maintainer, I want the documented level boundaries to state that transport, admission, and scheduling are caller-owned at every level, so that SDK changes do not accidentally absorb application responsibilities.
19. As an application developer, I want a recipe for local schema initialization, validation, commit subscription, and sync attachment, so that I do not copy the reference applications' bootstrap code blindly.
20. As an application developer, I want recipes that show the same exchange at Rust, wrapper, and SDK level, so that I can move between levels as my needs change.
21. As a Rust consumer, I want a per-feature capability table for SQL and KV, so that I can select features without reading the crate's build configuration.
22. As a Rust consumer, I want quickstart examples for KV and File System, so that my first build works without reverse-engineering the test suite.
23. As a Rust consumer, I want the feature relationships (sync, browser, staging, validation) explained, so that I understand what each feature adds before enabling it.
24. As a maintainer, I want all DX work to leave wire protocols and persisted formats unchanged, so that qualification evidence for existing synchronization behavior remains valid.
25. As a maintainer, I want wrapper conventions that will survive a later npm publication, so that publishing later is mechanical rather than a redesign.

## Implementation Decisions

### Ordered phases

Work is ordered by risk-adjusted value. Each phase is independently shippable.

**Phase 0 — Correctness and documentation truth**

- The KV WASM transaction returns a typed error when used after commit or rollback, replacing the current panic-on-`None` path. Semantics align with the SQL WASM transaction, which consumes its handle. This also resolves the crate-level convention violation (panic-style unwrap in place of an invariant-revealing error).
- The SQL TypeScript README's public-interface and typed-read sections are rewritten to describe the shipped query methods (parser-based execution and raw execution). One canonical call shape is documented; nonexistent aliases are removed.
- A File System operation matrix documents each operation per environment (native, browser). Truncate and local content length are exposed in the browser binding where the browser file API permits; operations the environment cannot support are documented as native-only with the reason.

**Phase 1 — One wrapper convention**

- Shared conventions across the KV, SQL, and File System TypeScript wrappers: camelCase methods; one close contract per handle kind reusing the existing pending-call-safe handle-lifetime pattern; one deadline numeric type; one sync-role representation; one transport interface shape; one admission-callback name (`canApply`).
- The File System wrapper imports its generated WASM declarations instead of hand-written duplicate interfaces.
- The SQL tagged lossless value type and the KV plain JSON value type are given distinguishable names at the package boundary.
- TypeScript error kinds carry the Rust error categories, mapped in the WASM bindings rather than inferred from message text. Structured migration error detail remains consistent with the unified model.
- Breaking wrapper API changes are acceptable because the project is unreleased; no compatibility shims or dual conventions are retained. Obsolete names and aliases are deleted.

**Phase 2 — Level map, recipes, and Rust consumer documentation**

- A synchronization level map documents four levels and their ownership: Rust facade (history validation, staging, atomic apply), TypeScript wrapper (the same session over caller byte frames), SDK (authorization, transport, scheduling, receipts), application (data format, validation, consent, wakeups). It states that transport, peer selection, admission, and scheduling are caller-owned at every level, and that local subscriptions do not observe remote-only writes.
- The SQL facade's API documentation groups operations into queries, hosting, sync sessions, and publication so the surface is navigable.
- Recipes document the application bootstrap pattern already proven by the reference applications (schema initialization, validation, commit subscription, sync attachment) and show the same exchange at Rust, wrapper, and SDK level. No new package or shared local-store abstraction is created.
- Per-feature capability tables for SQL and KV explain what each feature enables and how the sync, browser, staging, and validation features relate.
- Minimal quickstart examples are added for KV and File System, matching the existing SQL example style.

### Boundaries

- No engine, storage-format, wire-protocol, or persisted-data changes. Compatibility decision: persisted data and protocols are untouched; public wrapper and facade APIs may break freely per project policy, with no shims.
- Synchronization stays layered and transport-generic. No single "canonical sync mechanism" is imposed across levels, and no new sync entry points are added for DX alone.
- No new packages. The SDK continues to compose the wrappers structurally; the collection adapter keeps its existing seam.
- Packages remain workspace-private. Publication is a later, separate effort; current work only avoids decisions that would make publication a redesign.
- Browser File System capabilities follow the browser environment. Native parity is not a goal where the environment forbids it.
- The SDK's authentication, session, and Storage authorization behavior is unchanged.

## Testing Decisions

Good tests exercise external behavior through existing public seams, never implementation details. No new test seams are introduced; the highest existing seam for each change is used.

- **KV consumed transaction:** through the public TypeScript `Transaction` class in the existing KV Playwright browser tests (real IndexedDB), asserting a typed rejection after commit and after rollback, including a subsequent operation on the same handle. Prior art: existing KV browser tests for both entry points and the offline tarball packaging test, which must keep passing.
- **SQL documentation truth:** the documented query call shapes are exercised through the existing SQL example application smoke test and SQL Playwright browser tests, so the documented surface is the tested surface. Prior art: SQL example smoke test and package browser tests.
- **Wrapper conventions:** each wrapper's public API through its own Playwright browser tests and TypeScript type checks; the packed/tarball consumer check for SQL and KV proves the installed declarations match. Prior art: per-package `check`, `lint`, and browser tests.
- **File System binding parity and generated-type adoption:** public wrapper methods through the existing File System Chromium tests (local mutations, offline reopen, sync digest behavior), plus the crate's existing public-API compile checks for the Rust side. Prior art: File System browser tests, `public_api` integration test, and `trybuild` UI tests.
- **Error categories:** public wrapper error objects in browser tests assert category fields on real failures, not message text.
- **Rust facade documentation and examples:** the new examples compile and run as crate examples, and the curated feature sets plus Clippy cover the facade documentation changes. Prior art: existing SQL examples and `just test` curated sets.
- **Cross-cutting regression gate:** the SDK's vitest and Playwright suites, then the Password Manager and Logger real-backend synchronization specs, because those are the highest seams that prove application-level behavior did not change. Unit tests alone are insufficient for browser or synchronization behavior per project policy.

Qualification limits to record: browser coverage is Chromium-only; documentation and convention changes do not extend any support matrix or qualification claim in `README.md`.

## Out of Scope

- Publishing any package to npm or a registry, including tarball flows for KV, File System, or the SDK.
- Engine, query-language, storage-format, wire-protocol, or persisted-schema changes, including migrations.
- A shared local-store helper package, a unified cross-resource sync mechanism, or any new abstraction layer over the facades.
- Changes to SDK identity, session, pairing, presence, or Storage authorization semantics.
- Native File System features the browser environment cannot support, and any claim of native/browser parity beyond the documented matrix.
- Additional browser or platform qualification, SSR support, or native SDK targets.
- Feature-flag renames beyond documenting the existing graph, unless a later issue scopes them separately.
- The unrelated logger feature work already tracked in the tracker.

## Further Notes

- Findings behind this spec came from a read-only investigation of the facades, WASM crates, wrappers, SDK, services, and reference applications; no code was changed during investigation.
- The KV WASM crate already builds with unwind panic strategy, so the consumed-transaction panic is an avoidable failure mode rather than a hard environment constraint; the fix is at the binding layer, not in the engine.
- OPFS supports truncation, so missing browser truncate and local content length are binding gaps to close where permitted, not environment restrictions.
- The SDK currently composes the SQL and File System wrappers and does not depend on the KV wrapper; a future KV attachment in the SDK is a separate decision and is not required by this spec.
- Rust conventions in the repository (explicit imports, `expect` over `unwrap`, thin module roots, `no_std` by default) apply to all binding and facade edits in this work.

## Comments

All implementation tickets merged on `persistence-library-dx-integration`. Validation gaps: Logger 100 MiB real-backend scenario, full curated Rust test suite, workspace Clippy and CRAP. Browser coverage is Chromium-only; no support claims changed.
