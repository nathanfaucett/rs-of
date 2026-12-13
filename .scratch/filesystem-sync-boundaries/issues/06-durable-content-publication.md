# 06: Make content publication durable and reap orphaned revisions

**What to build:** Complete the existing staged Content Revision durability boundary. On native storage, fsync the containing file-id directory after the publication rename and before metadata commit. Reap unreferenced staged and published revisions on open so crashes and failed operations cannot leak content indefinitely. Preserve the established order — stage, sync, publish, metadata commit, commit — and do not add a second commit protocol.

**Blocked by:** 05 — Bind content integrity to Content Revisions.

**Status:** ready-for-agent

Work status: resolved

- [x] Native publication persists the rename in the containing directory with the same durability care already used for the retirement marker.
- [x] Reopen after a simulated failure before metadata commit exposes the prior visible revision and removes any orphaned published revision left by the failed operation.
- [x] Reopen removes abandoned temporary stages without deleting content referenced by any current File Entry.
- [x] Fault-injection tests at write, sync, publish, and metadata commit prove that each failure preserves a readable old or new revision, never a partially visible one.
- [x] Create, offset write, append, truncate, rename, fetched content publication, and whole-file eviction retain their current external semantics and cleanup behavior.
- [x] Browser staged-storage behavior is reviewed for the same orphan-cleanup invariant and receives matching tests where its backend requires changes; no parallel commit mechanism is introduced.
- [x] Admitted-write drain, retirement, deselection, and mounted-handle behavior remain unchanged.
- [x] Documentation accurately describes the tested durability boundary without claiming unrun power-loss or crash certification.
- [ ] Focused filesystem fault and reopen tests, curated Rust checks, Clippy, and affected FUSE/browser tests are run, with limits recorded.

**Base evidence:** Native staged content syncs the temporary file and publishes by rename but does not fsync the parent directory. A failure after rename and before metadata commit can leave an unreferenced published revision; current cleanup occurs only through whole-file eviction or dropping an uncommitted stage in the same process.


## Comments

- Implemented from `c17f8675`. Native publication syncs the file-ID directory and `.data` after rename and before metadata commit. Both backends reap abandoned stages and unreferenced revisions on fresh open under the existing exclusive lease. Browser publication moves a closed OPFS stage to the final name so an interrupted fetch cannot expose an empty final file. No public API, persisted metadata schema, or wire change; no migration or second commit protocol. Browser writes now require OPFS file moves.
- Red/green: the child-process restart test failed on an abandoned native stage before the fix. It now verifies process exit without destructors before file sync and after rename but before metadata commit. Each reopen preserves the old revision and unrelated current content and removes the orphan. Existing injected failures cover write, sync, publish, and metadata commit. This is not an OS crash, power-loss, or directory-sync fault test.
- Passed `cargo test -p file-system -p file-system-fuse --all-targets` (91 passed, 19 mount tests skipped by default). Ran those mounts separately: `cargo test -p file-system-fuse --test linux_mount --test linux_hardening -- --ignored --test-threads=1` (19 passed on Linux, including admitted operations, restart, retirement, and unmount). This did not run a Storage/Iroh mount composition.
- Passed filesystem `wasm-pack build --target web --out-dir ../../packages/file-system/pkg --features browser --locked`, TypeScript build and `--noEmit` check, Biome on the changed JS and browser tests, and `playwright test --config packages/file-system/browser-tests/playwright.config.mjs` (5 Chromium tests). Coverage includes OPFS orphan recovery, whole-file eviction on demotion, and an injected publication move failure followed by a successful fetch retry. The filtered pnpm WASM script rejected the local dependency symlink; the equivalent build command ran directly. Other browsers, Storage process/browser composition, and other OSes were not run.
- `cargo fmt --all -- --check` and `git diff --check` passed. `just test` timed out after 180 seconds during compilation of the first workspace set; the later curated feature sets did not run. `just clippy` failed on existing warnings in ordered sync and its tests/helpers after the new warnings were fixed. `just crap` timed out after 120 seconds during the instrumented compile; no CRAP results.
