# 01: Delete obsolete synchronization surfaces

**What to build:** Maintainers and application developers have one supported synchronization path. Delete the unused Rust Storage SDK, inactive Tauri synchronization command, legacy TypeScript SQL database handle and no-op synchronization method, duplicate create/open convenience APIs, placeholder synchronization backends, and their obsolete dependencies, tests, fixtures, and guidance. Preserve the active Application SDK, public SQL facade, Storage replication runtime, and native host lifecycle controls. Do not add replacements, versions, migrations, or compatibility adapters.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

- [ ] Obsolete crates, commands, exports, methods, adapters, tests, and documentation are deleted rather than deprecated or feature-flagged.
- [ ] No exported synchronization method returns success without performing work.
- [ ] No placeholder synchronization backend remains presented as a supported API.
- [ ] Native host IPC remains limited to lifecycle, verified local HTTPS, protected setup, trust consent, reset, and protected maintenance.
- [ ] Password Manager and the management application build against the retained supported clients.
- [ ] Manifests, generated declarations, lockfiles, and build scripts contain no dependencies made obsolete by the deletions.
- [ ] Focused application and package checks pass; broader product qualification remains explicitly assigned to later tickets.
