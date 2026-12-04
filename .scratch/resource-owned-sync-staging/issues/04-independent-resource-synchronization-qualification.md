# 04: Independent SQL, KV, and filesystem synchronization qualification

**What to build:** Operators can use different Device roots for independent SQL, KV, and filesystem Replicas without a global staging area or a second raw-file synchronization mechanism. Current documentation describes the owner-managed contract only.

**Blocked by:** 03: Resource-scoped cleanup and retirement fencing.

**Status:** ready-for-agent

- [x] Real Storage runtime workflows synchronize selected SQL, KV, and filesystem Resources between authorized endpoints with different roots. Restart reopens the same canonical Replicas and retained data remains available through owner interfaces.
- [x] Concurrent offline edits converge through each Resource's native history: SQL Logical Rows and Tombstones, KV generations and values, and filesystem metadata and Content Revisions. Timestamps, filenames, modification order, and raw-file replacement do not decide the result.
- [x] SQL and KV Replica files are not represented as `offs` File Entries. The parent Replica root is not mounted or synchronized as a filesystem, and no generic untracked-file API is added for Resource synchronization.
- [x] Filesystem content staging remains within the owning filesystem Replica. KV uses its owner-managed exchange without a SQL stage. SQL uses only its Resource-owned staging under the configured root.
- [x] Concurrent Resources in separate User/Application namespaces remain isolated. A failed attempt or unavailable root in one does not write, clean, block, or report success for another.
- [x] No global staging directory is created, Resource contents do not enter the shared Node control store, and no staging or Replica disk path appears in a public HTTP, SDK, catalog, or sync contract.
- [x] Existing `ofdb-kv` history and `offs` synchronization and staged-content regressions pass. The affected Password Manager real-backend browser regression remains green.
- [x] Obsolete staging guidance and tests are deleted. Current owner and Storage documentation describe one path-free, Resource-owned contract without legacy migration or compatibility instructions.
- [x] Run focused owner and Storage tests, applicable Rust feature-powerset and Clippy checks, and the affected browser checks. Record actual results and qualification limits; do not claim unrun checks.

Advances M2: Single-Node encrypted synchronization and M3: Two-Device offline use and administration.

## Qualification

Base and integration tip: `ca2e80888f9eeb63e7965773b1fe4dc29ee28e86`. Ticket 04 changes tests and documentation only. No migration, OpenAPI, SDK, wire, or persisted-format change.

- Native Storage: selected SQL and KV converge through real Iroh DATA streams on different Device roots. SQL deletes a Logical Row while the other Replica still has it. KV deletes one key and recreates another while the peer holds the old generation. Both reopen and read the expected state. An admitted SQL stream stalls and is reset while KV in a different Application namespace completes. A detached Device root denies SQL and is not recreated. This does not qualify concurrent recovery across two Users or during a whole-Device root outage.
- Filesystem: the authorized content test denies staged publication, reconnects, fetches both directions, and reopens both Replicas with the retained Content Revision and bytes. The opt-in two-Full FUSE test passed (1), including offline edits, rename, truncate and deletion. The filesystem owner suite passed (80), including staged fetch cancellation, cleanup and publication fencing.
- SQL owner tests passed (17; 1 ignored). KV facade tests with `in-memory,redb,sync` passed (20; 2 ignored); the opt-in KV Redb reopen test passed (1). Storage service passed (43). Storage WebSocket tests passed (20). The native DB test initially overflowed its stack; boxing the test future fixed that. The new KV generation check initially held a Client across reopen; releasing it fixed the lock error.
- The final `storage-server --features sync --lib` run had 112 passes, 4 failures and 3 ignored. Both socket authorization failures reproduce alone when the fixture initializes an incompatible Management schema. The remote-policy test reproduces alone with a Redb lock on the second runtime open. The replication invalidation test timed out in the broad run and passed twice alone. No unrelated fixes were made.
- SQL and KV focused library feature powersets passed (7 combinations each); the filesystem library powerset passed (4). Storage's focused powerset stopped on `network` alone: the OpenAPI router references `canonical_openapi`, whose function requires `independent`. The same combination fails alone. Focused Clippy passed with warnings; `cargo fmt --all -- --check` and `git diff --check` passed. Workspace-wide powerset and CRAP were not run; no production Rust changed.
- Offline pnpm install, E2E preparation on retry, E2E type check, changed-file Biome lint, and the fixture backend build passed. Biome format check reports existing format drift in the Create fixture, also present at the base. The seeded Password Manager Chromium spec passed (4), including real upload and fresh-profile unlock. Fresh Create initially bypassed Node discovery and hit CORS; it next hit a Playwright single-page context error. After fixture fixes, the run reached ciphertext checks, offline update and reconnect, backend restart, fresh-browser restore and independent-history merge. The full test still failed waiting for the intercepted cross-tab sync socket. An instrumented retry passed that point and failed waiting for second-User sync after Resource lookup returned 404. Neither late scenario is qualified. Other browser engines were not run.
- Tests check for the absence of a global stage path and the tested SQL/KV payloads in the shared Node store. No public path contract changed. A combined test of filesystem content in shared-control mode and exhaustive checks for paths in public payloads were not run.

## Staging merge follow-up

- **Isolation:** Two real WebSocket exchanges reach publication with separate writers and the same Resource ID in two User/Application namespaces. Deleting one destination blocks its pending publication without blocking or changing the other. The prior native DATA runs above cover SQL/KV isolation and a detached Device root. Loss of a volume shared by multiple Replicas is not an isolation guarantee.
- **Placement and contracts:** The concurrent WebSocket test checks that no global stage path is created and the published marker does not enter the shared Node control store. The prior native shared-control workflow checks this for SQL and KV payloads. The filesystem workflow checks content publication and reopen under the owning Replica. No OpenAPI, SDK, catalog payload, or sync-wire format changed; the root failure uses an existing abort reason.
- **Owner regressions:** `cargo test --offline --locked -p ofdb-kv -p file-system --features ofdb-kv/in-memory,ofdb-kv/redb,ofdb-kv/sync` passed (KV: 20 tests plus two doctests, two pre-existing ignores; filesystem: 80 tests). The combined owner/browser checkbox stays open pending browser-owner evidence.
- **Qualification limit:** The real Storage filesystem content test passed. The native shared-control SQL/KV rerun timed out waiting for KV while SQL was stalled; it did not reach the root and no-fallback assertions in that run. The longer combined native suite was stopped after several minutes. No broad or browser fixtures were changed by the owner follow-up.

## Merge qualification

Work status: resolved. On combined code commit 42e3a094, Storage all-targets passed (171 passed, 3 ignored, two test threads). All 34 Storage library feature combinations and the network-only all-targets check passed before the final fixture-only fixes. KV and filesystem owner suites and both Chromium flows passed. The matched focused CRAP comparison improved from 44 to 39 functions above 30; strict focused CRAP still fails on both revisions. Workspace coverage timed out during compilation on both revisions and is not qualified.
