# 01: Delete obsolete synchronization surfaces

**What to build:** Maintainers and application developers have one supported synchronization path. Delete the unused Rust Storage SDK, inactive Tauri synchronization command, legacy TypeScript SQL database handle and no-op synchronization method, duplicate create/open convenience APIs, placeholder synchronization backends, and their obsolete dependencies, tests, fixtures, and guidance. Preserve the active Application SDK, public SQL facade, Storage replication runtime, and native host lifecycle controls. Do not add replacements, versions, migrations, or compatibility adapters.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent
**Work status:** resolved

- [x] Obsolete crates, commands, exports, methods, adapters, tests, and documentation are deleted rather than deprecated or feature-flagged.
- [x] No exported synchronization method returns success without performing work.
- [x] No placeholder synchronization backend remains presented as a supported API.
- [x] Native host IPC remains limited to lifecycle, verified local HTTPS, protected setup, trust consent, reset, and protected maintenance.
- [x] Password Manager and the management application build against the retained supported clients.
- [x] Manifests, generated declarations, lockfiles, and build scripts contain no dependencies made obsolete by the deletions.
- [x] Focused application and package checks pass; broader product qualification remains explicitly assigned to later tickets.

## Comments

- Resolution: deleted the unused Rust SDK, inactive Tauri source, legacy SQL handle/create/open methods, and placeholder collection sync adapter. Kept the Application SDK, SQL facade, Storage runtime, and native lifecycle IPC. Updated architecture guidance.
- Checks passed: `pnpm frontend:prepare`, `pnpm sdk:build`; storage-client test/check/build (42 tests); storage-db-collection test/check/build/lint (50); SDK test/check/build (126); app test/build (60); Password Manager check/test/build (133) and isolated authentication tests (3).
- Follow-up: Biome formatting on the changed Storage Client source resolved its lint failure. Storage Client check, 42 tests, build, and lint passed. Rebuilding IdP client declarations also resolved the app type errors; app check passed with 0 errors and 0 warnings. Acceptance 7 is complete. Full sync/system qualification remains assigned to later tickets.
