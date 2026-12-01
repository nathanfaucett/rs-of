# 09: Initialize services with the complete current schema

**What to build:** Service databases initialize from one idempotent current schema definition. Startup does not replay historical internal migrations on retained stores.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Work status:** resolved

- [x] Fresh stores receive every table and invariant required by the current services.
- [x] Repeated current initialization is safe and does not duplicate state.
- [x] Incompatible retained schemas are rejected without applying historical additions or modifying data.
- [x] Internal migration playback and obsolete migration artifacts are removed.
- [x] The public application-supplied SQL migration framework remains unchanged.
- [x] Focused service tests and applicable fresh-Create and restart scenarios pass.

## Comments

Resolved. One current schema initializer validates exact tables and indexes without migration playback. Five schema tests, adapter reopen, and real remote reconnect passed. PostgreSQL live validation is present but ignored without OF_TEST_POSTGRES_URL.
