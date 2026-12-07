# 08: Add Storage-owned KV Selection and Replica isolation

**What to build:** An authorized Resource owner can manage KV Selection through the same Storage-owned model used for SQL. One approved Device can retain KV Replicas for several Users and Applications without sharing namespaces or cleanup. Native KV history exchange uses the Storage replication runtime and current Device, Management, Resource, and Selection policy. SQL and Password Manager behavior remains unchanged.

**Blocked by:** 07 — Add Storage-owned SQL Selection and native replication.

**Status:** ready-for-agent
**Work status:** resolved

- [x] KV Selection uses the exact `(User subject, Application, Resource kind, Resource ID, Device)` relationship through Storage and generated clients.
- [x] Selection administration enforces Management Permission, Device approval and configuration, and exact KV Resource access.
- [x] Multiple Users and Applications can hold isolated KV Replicas on one approved Device.
- [x] Native KV history exchange validates current policy independently on both peers and uses the existing KV owner protocol.
- [x] KV deselection retires only the selected Device-local KV Replica and does not delete the logical Resource or affect SQL or filesystem state.
- [x] Cleanup and conflict handling for one namespace cannot enumerate, activate, or remove another namespace's copies.
- [x] SQL Selection and replication checks still pass, and Password Manager requires no KV or Device Selection.
- [x] Public multi-User and multi-Application KV Selection and Replica-isolation acceptance passes.

## Comments

- **2026-12-07 implementation and verification:** `cargo test -p storage-server --test storage_selection --test storage_replication_selection` passed (3 tests). This covers public Storage Selection CRUD and authorization, SQL replication regression, and real two-runtime Iroh KV replication for two Users and Applications. Deselecting one Device-local KV copy retained the logical Resource, the source copy, and the other namespace's Replica.
- `pnpm openapi:export && pnpm openapi` passed. The generated Storage API client built, and its tests passed (42 tests). OpenAPI Generator emitted `ApplicationJson` rename warnings.
- Storage service tests passed (42 tests). App lint, tests, and build passed. Password Manager check, lint, build, and tests passed (130 tests). `cargo fmt --all -- --check` passed. Focused Clippy for changed Rust crates passed with existing warnings; the Svelte autofixer reported no issues.
- The app type check still reports 11 existing `env.PUBLIC_*` index-signature errors in four unrelated files; it reports none in `StorageInventory.svelte`. `just clippy` fails on existing duplicate dependency-version warnings under `-D warnings`. Workspace feature-powerset tests fail on existing `of-model` no-default-feature `Id::now_v7` and two Device client token tests. `just crap` timed out after 30 minutes while compiling the workspace.
- Filesystem Selection, offline convergence, and complete revocation remain out of scope or unqualified.
