# 08: Initialize Password Manager with one current vault schema

**What to build:** Password Manager initializes fresh vaults with one complete current schema, rejects unsupported stores without modification, and applies current validation to every edited field.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] Vault opening no longer runs a versioned internal migration plan.
- [ ] The obsolete migrated flag and its consumers are removed.
- [ ] Unsupported vault schemas are rejected without deleting or upgrading retained data.
- [ ] Unchanged invalid legacy Boolean values no longer bypass current edit validation.
- [ ] Current create, edit, reopen, backup, restore, and synchronization behavior passes focused and real-backend tests.
- [ ] Password Manager remains an example and receives no boot provisioning.
