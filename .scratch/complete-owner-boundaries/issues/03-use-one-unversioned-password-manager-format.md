# 03: Use one unversioned Password Manager format

**What to build:** A Password Manager User works with one unversioned local database and Storage creation key named `password-manager`. Local encrypted CRUD, lock/unlock, backup, restore, and offline reopen use one current vault format. Delete legacy versioned database discovery, vault authentication migration, old backup import, retired creation-key fallback, and legacy reset compatibility. Unsupported data is refused without modification; no automatic migration or deletion occurs.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent
**Work status:** resolved

- [x] `password-manager` is the only local database name and Storage creation key used by the application.
- [x] Creating, unlocking, editing, locking, backing up, restoring, and reopening a current encrypted vault works without identity or a Sync Server.
- [x] Legacy vault authentication migration and retired backup import paths are absent.
- [x] The application does not probe, read, migrate, or fall back to retired database or Resource names.
- [x] Unsupported vault data and backups fail with clear guidance and remain byte-for-byte unmodified.
- [x] Restore does not overwrite an existing vault, and pending synchronization recovery still blocks destructive reset.
- [x] Focused Password Manager tests and the real service-worker offline check pass; remote synchronization qualification remains assigned to ticket 04.

## Comments

Removed the retired versioned-format compatibility paths and documented the single current format. The current reset recovery guards remain. Checks passed: `pnpm lint`, `pnpm test` (130 tests), `pnpm test:offline` (3 browser tests), `pnpm exec svelte-check --tsconfig ./tsconfig.json --fail-on-warnings`, `pnpm frontend:prepare`, and `git diff --check`. The reset script was not run because it is destructive. Remote synchronization qualification remains with ticket 04.
