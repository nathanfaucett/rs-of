# 08: Initialize Password Manager with one current vault schema

**What to build:** Password Manager initializes fresh vaults with one complete current schema, rejects unsupported stores without modification, and applies current validation to every edited field.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Work status:** resolved

- [x] Vault opening no longer runs a versioned internal migration plan.
- [x] The obsolete migrated flag and its consumers are removed.
- [x] Unsupported vault schemas are rejected without deleting or upgrading retained data.
- [x] Unchanged invalid legacy Boolean values no longer bypass current edit validation.
- [x] Current create, edit, reopen, backup, restore, and synchronization behavior passes focused and real-backend tests.
- [x] Password Manager remains an example and receives no boot provisioning.

## Comments

Resolved. One current vault schema, strict retained-store validation, and current field checks are used. Password Manager build/unit/lint/type checks, 5 backend Vitest, and 27 Playwright scenarios passed. No boot provisioning was added.
