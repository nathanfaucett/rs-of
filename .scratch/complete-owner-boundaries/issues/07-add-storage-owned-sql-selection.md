# 07: Add Storage-owned SQL Selection and native replication

**What to build:** An authorized Resource owner can create, read, and remove SQL Selection through Storage and the management application. Selection names one approved Device and one exact User/Application SQL Resource. Storage validates Management Permission, Device approval and configuration, and Resource access independently. One approved Device can hold authorized SQL Replicas for multiple Users. Native SQL replication uses only the Storage runtime, while Password Manager browser synchronization remains independent of Selection.

**Blocked by:** 05 — Hide persistence engines behind public Database facades; 06 — Establish Installation-level Device lifecycle.

**Status:** ready-for-agent
**Work status:** blocked on Password Manager browser sync validation

- [x] Storage persists and serves current desired SQL Selection for an exact `(User subject, Application, Resource, Device)` relationship.
- [x] Generated Storage clients and the management application support Selection create, read, and delete without Device Selection APIs.
- [x] Selection administration requires current Management Permission, approved Device configuration, and exact Resource access.
- [x] Desired Selection is distinguishable from Replica readiness and is not presented as synchronization completion.
- [x] Two Users can select their SQL Resources onto the same approved Device and retain namespace-isolated Replicas.
- [x] Native SQL exchange resolves trusted current policy on both peers and never trusts handshake namespace or Selection claims.
- [x] SQL deselection retires only the exact Device-local Replica and leaves the Resource and other Replicas intact.
- [ ] Password Manager browser synchronization passes without SQL Selection.
- [x] Public multi-User SQL Selection and replication acceptance passes; offline convergence and complete revocation qualification remain assigned to ticket 10.

## Comments

- **2026-12-06 implementation and verification update:** OpenAPI export and client generation passed with `pnpm openapi:export && pnpm openapi`. Focused Storage CRUD and runtime replication tests passed. They cover independent Management and Device denials for create/list/delete, exact Resource namespaces, two-User SQL replication, forged handshake rejection, and exact local-copy retirement after deselection. The targeted unified-server Create runtime test passed. `cargo fmt --all -- --check` and focused Storage Clippy completed; Clippy emitted warnings.
- The Management app shows desired Selection and separate Replica readiness (`Not reported`). The Svelte autofixer and Biome check passed for the edited components. The app-wide check did not pass: it reports 11 TypeScript errors in four unmodified files for public environment variables accessed through index signatures.
- Password Manager browser sync remains unverified. `pnpm frontend:prepare` failed while compiling `db/wasm`; `pnpm --filter @ofsdk/password-manager run test:sync` then timed out because Vite could not resolve the missing `packages/sql/pkg/ofdb_wasm.js` module. The acceptance box remains unchecked.
- This evidence does not qualify offline convergence or complete revocation; those remain assigned to ticket 10.
