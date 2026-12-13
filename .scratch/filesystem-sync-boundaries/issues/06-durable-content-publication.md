# 06: Make content publication durable and reap orphaned revisions

**What to build:** Complete the existing staged Content Revision durability boundary. On native storage, fsync the containing file-id directory after the publication rename and before metadata commit. Reap unreferenced staged and published revisions on open so crashes and failed operations cannot leak content indefinitely. Preserve the established order — stage, sync, publish, metadata commit, commit — and do not add a second commit protocol.

**Blocked by:** 05 — Bind content integrity to Content Revisions.

**Status:** ready-for-agent

- [ ] Native publication persists the rename in the containing directory with the same durability care already used for the retirement marker.
- [ ] Reopen after a simulated failure before metadata commit exposes the prior visible revision and removes any orphaned published revision left by the failed operation.
- [ ] Reopen removes abandoned temporary stages without deleting content referenced by any current File Entry.
- [ ] Fault-injection tests at write, sync, publish, and metadata commit prove that each failure preserves a readable old or new revision, never a partially visible one.
- [ ] Create, offset write, append, truncate, rename, fetched content publication, and whole-file eviction retain their current external semantics and cleanup behavior.
- [ ] Browser staged-storage behavior is reviewed for the same orphan-cleanup invariant and receives matching tests where its backend requires changes; no parallel commit mechanism is introduced.
- [ ] Admitted-write drain, retirement, deselection, and mounted-handle behavior remain unchanged.
- [ ] Documentation accurately describes the tested durability boundary without claiming unrun power-loss or crash certification.
- [ ] Focused filesystem fault and reopen tests, curated Rust checks, Clippy, and affected FUSE/browser tests are run, with limits recorded.

**Current evidence:** Native staged content syncs the temporary file and publishes by rename but does not fsync the parent directory. A failure after rename and before metadata commit can leave an unreferenced published revision; current cleanup occurs only through whole-file eviction or dropping an uncommitted stage in the same process.
