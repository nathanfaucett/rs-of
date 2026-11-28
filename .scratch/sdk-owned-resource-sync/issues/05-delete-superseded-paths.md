# 05: Delete superseded sync and recovery paths

**What to build:** Password Manager has one supported sync workflow. Users see normal connect, restore, merge, and sync controls, not legacy recovery or Resource ID prompts. See the [spec](../spec.md).

**Blocked by:** [02: Resume sync from a verified binding](02-resume-verified-sync.md), [04: Merge independent current-format histories](04-merge-current-histories.md).

Status: ready-for-agent

- [ ] Delete replaced orchestration as each new path lands. Remove any remaining manual ID controls, legacy Resource and replica recovery, old vault upgrades, superseded wrappers, and their obsolete fixtures and docs. Keep no shims or parallel app paths.
- [ ] Do not read, convert, or delete old persisted data. Add no migrations or versioned metadata. Keep current local CRUD, encrypted backup import/export, working low-level owner operations, and administrative Resource IDs.
- [ ] Update current workflow docs and the target ownership description. Keep claims within tested support and do not link stable docs to the issue tracker.
- [ ] Run the real-backend browser workflows and affected package checks. Verify there is no raw ID entry or required ID confirmation. No claim of legacy recovery or backward compatibility remains.
