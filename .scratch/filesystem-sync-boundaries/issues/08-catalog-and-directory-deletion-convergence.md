# 08: Make catalog renames converge and directory deletion explicit

**What to build:** Add a totally ordered revision to live filesystem catalog entries and update it on rename. Catalog import keeps permanent tombstone precedence but resolves live entries deterministically by that revision, so a Resource rename converges across Devices and late joiners. At the public filesystem facade, reject deletion of a non-empty directory without changing its subtree; empty-directory tombstones and ordinary file deletion keep their existing behavior. Recursive deletion and a new management UI remain out of scope.

**Blocked by:** None.

**Status:** ready-for-agent

- [ ] Renaming a filesystem Resource through the owning catalog/Storage interface advances its catalog revision and propagates the new name to another Replica and to a late joiner.
- [ ] Two concurrent renames resolve to the same winner on every Replica using the total revision order and deterministic tie-break, without requiring wall-clock agreement.
- [ ] A catalog tombstone always dominates live entries, so an older or newer live update cannot resurrect a deleted Resource.
- [ ] Existing names and identities remain stable when no rename occurs; catalog merge does not create duplicate Resources.
- [ ] Deleting a non-empty directory returns an explicit error and leaves the directory and every descendant File Entry unchanged.
- [ ] Deleting an empty directory creates the usual synchronized tombstone; deleting a regular file is unchanged, and removing a tree still requires explicit per-entry deletion.
- [ ] The FUSE adapter continues to refuse non-empty directory removal through the same public behavior, with no separate recursive-delete mechanism added.
- [ ] The unreleased catalog schema change and deletion contract are documented without migrations or compatibility shims.
- [ ] Focused catalog convergence, late-joiner, tombstone, directory deletion, and affected Storage/FUSE tests are run, with limits recorded.

**Current evidence:** Current catalog import retains the existing live entry and ignores every incoming live entry, so names cannot converge even though tombstones correctly win. Filesystem deletion removes only the exact path key and does not check children, which can leave orphaned descendants; the FUSE adapter separately refuses non-empty directory removal.
