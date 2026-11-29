# 05: Delete dead synchronization artifacts and guidance

**What to build:** The repository contains no orphan tests for removed behavior, nonexistent-path fixtures, commented deprecated exports, or guidance for the removed continuous-sync runner.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] Confirmed dead tests, fixtures, commented exports, and obsolete guidance are deleted.
- [ ] No active current synchronization API or test is removed.
- [ ] Current subscription and commit-notification documentation remains accurate.
- [ ] Affected crate and package checks confirm that no live consumer referenced the deleted artifacts.
