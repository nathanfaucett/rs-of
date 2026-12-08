# 07: Add Storage-owned SQL Selection and native replication

**What to build:** An authorized Resource owner can create, read, and remove SQL Selection through Storage and the management application. Selection names one approved Device and one exact User/Application SQL Resource. Storage validates Management Permission, Device approval and configuration, and Resource access independently. One approved Device can hold authorized SQL Replicas for multiple Users. Native SQL replication uses only the Storage runtime, while Password Manager browser synchronization remains independent of Selection.

**Blocked by:** 05 — Hide persistence engines behind public Database facades; 06 — Establish Installation-level Device lifecycle.

**Status:** ready-for-agent
**Work status:** resolved

- [x] Storage persists and serves current desired SQL Selection for an exact `(User subject, Application, Resource, Device)` relationship.
- [x] Generated Storage clients and the management application support Selection create, read, and delete without Device Selection APIs.
- [x] Selection administration requires current Management Permission, approved Device configuration, and exact Resource access.
- [x] Desired Selection is distinguishable from Replica readiness and is not presented as synchronization completion.
- [x] Two Users can select their SQL Resources onto the same approved Device and retain namespace-isolated Replicas.
- [x] Native SQL exchange resolves trusted current policy on both peers and never trusts handshake namespace or Selection claims.
- [x] SQL deselection retires only the exact Device-local Replica and leaves the Resource and other Replicas intact.
- [x] Password Manager browser synchronization passes without SQL Selection.
- [x] Public multi-User SQL Selection and replication acceptance passes; offline convergence and complete revocation qualification remain assigned to ticket 10.

## Comments

- **2026-12-06 implementation and verification update:** OpenAPI export and client generation passed with `pnpm openapi:export && pnpm openapi`. Focused Storage CRUD and runtime replication tests passed. They cover independent Management and Device denials for create/list/delete, exact Resource namespaces, two-User SQL replication, forged handshake rejection, and exact local-copy retirement after deselection. The targeted unified-server Create runtime test passed. `cargo fmt --all -- --check` and focused Storage Clippy completed; Clippy emitted warnings.
- The Management app shows desired Selection and separate Replica readiness (`Not reported`). The Svelte autofixer and Biome check passed for the edited components. The initial app check did not pass; the final check after generating the IdP client declarations passed with 0 errors and warnings.
- The first browser attempt could not start because `db/wasm` used removed KV facade names. After fixing the imports, `pnpm frontend:prepare` passed. A follow-up attempt found a stale test server in the ticket worktree; the final run used a separate port range and passed.
- **2026-12-06 final verification:** `cargo test -p storage-server --test storage_selection --test storage_replication_selection` passed (2 tests); `pnpm --filter @ofsdk/app check` passed (0 diagnostics); `pnpm frontend:prepare` and `pnpm --filter @ofsdk/idp-client run build` passed; `OF_SYNC_PORT_BASE=18430 pnpm --filter @ofsdk/password-manager run test:sync` passed (1 real-backend Chromium test). Browser sync ran without SQL Selection.
- Offline convergence and complete revocation remain unqualified; those are assigned to ticket 10.
