# 09: Add Storage-owned filesystem Selection and Residency boundaries

**What to build:** An authorized Resource owner can manage filesystem Selection through Storage and generated clients. One approved Device can hold namespace-isolated filesystem Replicas for multiple Users and Applications. Storage maps Selection to local Replica lifecycle while `offs` retains ownership of paths, metadata, content, Residency mechanics, and reconciliation. Users can distinguish Selection, Resource access, Residency, and content readiness in the management application.

**Blocked by:** 07 — Add Storage-owned SQL Selection and native replication.

**Status:** ready-for-agent
**Work status:** resolved

- [x] Filesystem Selection uses the exact namespace, Resource, and Device relationship through Storage and generated clients.
- [x] Selection administration enforces Management Permission, Device approval and configuration, and exact filesystem Resource access.
- [x] Multiple Users and Applications can hold isolated filesystem Replicas on one approved Device.
- [x] Filesystem metadata exchange uses current trusted policy and the existing `offs` owner protocol without handshake-derived authorization.
- [x] Filesystem deselection retires only the selected local Replica and does not delete the logical Resource or affect SQL or KV state.
- [x] Full and Passthrough Residency remain Device-local content policy and are not presented as Selection, ownership, or proof of content availability.
- [x] Passthrough writes and unauthorized or unavailable content reads fail without changing Resource ownership or Selection.
- [x] Public filesystem Selection, namespace-isolation, deselection, and Residency-boundary acceptance passes.

## Comments

- **2026-12-07 implementation and verification:** The public Storage Selection contract test passed. It checks filesystem Resource Selection across exact `(User, Application)` namespaces, including a shared User with different Applications and different Users with a shared Application. It also checks management permission, Device configuration, exact Resource access, and deselection without deleting the logical Resource. The real one-Device Storage runtime test passed. It selects two filesystem Replicas, writes under Full Residency, switches one to Passthrough, confirms writes and unavailable reads fail while Selection stays unchanged, then deselects one and confirms only that local copy is retired while its logical Resource and the other namespace's local copy remain.
- `pnpm openapi:export` and `pnpm openapi` passed. The IdP generated declarations and frontend dependencies were built before app checks. Storage client build, check, lint, and tests passed (42 tests). App build, lint, and tests passed (60 tests). App check still reports 11 `env.PUBLIC_*` index-signature errors in four unrelated files. `cargo fmt --all -- --check`, focused Storage Clippy, Storage service tests (42), and filesystem tests passed. Clippy reports existing repository warnings.
- The full Storage replication test file still fails in its existing KV multi-Device test when it opens the second local KV Replica: `Database already open. Cannot acquire lock.` The failure also occurs when that test runs alone. This ticket does not change KV behavior.
- Merged the available local integration ref (`44e95142`); it was already the ticket branch base. The remote has no branch by that name. Reran the public Selection and real filesystem runtime acceptance tests after the merge; both passed.
- Storage now resolves filesystem replication authorization from current Device identity, Storage Selection, and the registered filesystem Resource catalog. No Storage-authorized filesystem peer metadata-exchange test was added, so this behavior remains unqualified. Native multi-Device convergence stays with ticket 10.

- **2026-12-07 follow-up and final verification (supersedes the earlier KV-failure and missing-peer-test notes):** Compared the KV multi-Device replication test with baseline `44e951420861c0f598af89f0c74c0e486bb9416a`: it passed at baseline, failed after the filesystem authorizer was added with a strong runtime reference (`Database already open`), and passes with a `Weak<ScopedFileSystemRuntime>` capture. The stored Passthrough-reader callback retained the authorizer and its database runtime; the strong filesystem-runtime reference formed a cycle and kept the local database handle alive. The weak reference is upgraded only for filesystem catalog checks.
- Filesystem metadata exchange now has real two-Storage-runtime coverage through Storage sockets and `offs`: selected directory metadata arrives; file content remains `ContentUnavailable`; an approved endpoint with a syntactically valid filesystem Hello is rejected after its current Selection is absent. This verifies current Storage policy and that Hello claims do not authorize.
- `git merge --no-edit integration/complete-owner-boundaries` reported `Already up to date`; the integration tip was `44e951420861c0f598af89f0c74c0e486bb9416a`.
- `cargo test -q -p storage-server --no-default-features --features network --test storage_selection -- --nocapture` passed. `cargo test -q -p storage-server --no-default-features --features network --test storage_replication_selection -- --nocapture` passed all 4 tests. The isolated KV replication, filesystem namespace/Residency/deselection, and filesystem metadata-peer test filters also passed (1 test each).
- `cargo fmt --all -- --check` and `git diff --check` passed. `pnpm openapi:export`, `pnpm openapi`, and Storage client `build:esm`, `check`, `lint`, and `test` passed (42 tests). IdP declarations were built with `pnpm --filter @ofsdk/idp-client run build:esm` before app checks. App `build`, `lint`, and `test` passed (60 tests); Svelte autofixer reported no issues in either changed component.
- App `check` still fails with 11 `env.PUBLIC_*` index-signature errors in four unchanged files (`storageApiUrl.svelte.ts`, `oidc.svelte.ts`, `idpClient.svelte.ts`, and `managementClient.svelte.ts`). These are outside this ticket change.
- Remaining limits: this does not qualify filesystem content synchronization, offline multi-Device convergence, complete revocation, or a rendered browser UI flow. KV multi-Device behavior is unchanged apart from breaking the leaked runtime reference; ticket 10 still owns native convergence.
