# 08: Make catalog renames converge and directory deletion explicit

**What to build:** Add a totally ordered revision to live filesystem catalog entries and update it on rename. Catalog import keeps permanent tombstone precedence but resolves live entries deterministically by that revision, so a Resource rename converges across Devices and late joiners. At the public filesystem facade, reject deletion of a non-empty directory without changing its subtree; empty-directory tombstones and ordinary file deletion keep their existing behavior. Recursive deletion and a new management UI remain out of scope.

**Blocked by:** None.

**Status:** ready-for-agent

Work status: resolved

- [x] Renaming a filesystem Resource through the owning catalog/Storage interface advances its catalog revision and propagates the new name to another Replica and to a late joiner.
- [x] Two concurrent renames resolve to the same winner on every Replica using the total revision order and deterministic tie-break, without requiring wall-clock agreement.
- [x] A catalog tombstone always dominates live entries, so an older or newer live update cannot resurrect a deleted Resource.
- [x] Existing names and identities remain stable when no rename occurs; catalog merge does not create duplicate Resources.
- [x] Deleting a non-empty directory returns an explicit error and leaves the directory and every descendant File Entry unchanged.
- [x] Deleting an empty directory creates the usual synchronized tombstone; deleting a regular file is unchanged, and removing a tree still requires explicit per-entry deletion.
- [x] The FUSE adapter continues to refuse non-empty directory removal through the same public behavior, with no separate recursive-delete mechanism added.
- [x] The unreleased catalog schema change and deletion contract are documented without migrations or compatibility shims.
- [x] Focused catalog convergence, late-joiner, tombstone, directory deletion, and affected Storage/FUSE tests are run, with limits recorded.

**Current evidence:** Public catalog tests cover rename exchange by snapshot import, deterministic concurrent rename resolution, late join, and permanent tombstone precedence. Public filesystem tests cover rejection without subtree changes and synchronization after bottom-up removal. Focused Storage and Linux FUSE checks passed.

**Qualification limits:** Catalog convergence is tested through explicit snapshot exchange, not automatic Storage transport. No new HTTP, browser, WAN, or multi-Device offline qualification.

## Comments

The integration review added automatic native Storage propagation. A real-peer test verifies that a late joiner receives the catalog name, a connected replica receives a rename, and a different owner cannot see the record. Focused filesystem and Storage tests and a Linux FUSE removal test passed during ticket implementation. Workspace `just test` and `just crap` timed out; strict Clippy reported existing warnings.
