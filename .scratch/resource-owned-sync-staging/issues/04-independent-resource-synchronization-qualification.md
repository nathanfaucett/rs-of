# 04: Independent SQL, KV, and filesystem synchronization qualification

**What to build:** Operators can use different Device roots for independent SQL, KV, and filesystem Replicas without a global staging area or a second raw-file synchronization mechanism. Current documentation describes the owner-managed contract only.

**Blocked by:** 03: Resource-scoped cleanup and retirement fencing.

**Status:** ready-for-agent

- [ ] Real Storage runtime workflows synchronize selected SQL, KV, and filesystem Resources between authorized endpoints with different roots. Restart reopens the same canonical Replicas and retained data remains available through owner interfaces.
- [ ] Concurrent offline edits converge through each Resource's native history: SQL Logical Rows and Tombstones, KV generations and values, and filesystem metadata and Content Revisions. Timestamps, filenames, modification order, and raw-file replacement do not decide the result.
- [ ] SQL and KV Replica files are not represented as `offs` File Entries. The parent Replica root is not mounted or synchronized as a filesystem, and no generic untracked-file API is added for Resource synchronization.
- [ ] Filesystem content staging remains within the owning filesystem Replica. KV uses its owner-managed exchange without a SQL stage. SQL uses only its Resource-owned staging under the configured root.
- [ ] Concurrent Resources in separate User/Application namespaces remain isolated. A failed attempt or unavailable root in one does not write, clean, block, or report success for another.
- [ ] No global staging directory is created, Resource contents do not enter the shared Node control store, and no staging or Replica disk path appears in a public HTTP, SDK, catalog, or sync contract.
- [ ] Existing `ofdb-kv` history and `offs` synchronization and staged-content regressions pass. The affected Password Manager real-backend browser regression remains green.
- [ ] Obsolete staging guidance and tests are deleted. Current owner and Storage documentation describe one path-free, Resource-owned contract without legacy migration or compatibility instructions.
- [ ] Run focused owner and Storage tests, applicable Rust feature-powerset and Clippy checks, and the affected browser checks. Record actual results and qualification limits; do not claim unrun checks.

Advances M2: Single-Node encrypted synchronization and M3: Two-Device offline use and administration.
