# 09: Initialize services with the complete current schema

**What to build:** Service databases initialize from one idempotent current schema definition. Startup does not replay historical internal migrations on retained stores.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] Fresh stores receive every table and invariant required by the current services.
- [ ] Repeated current initialization is safe and does not duplicate state.
- [ ] Incompatible retained schemas are rejected without applying historical additions or modifying data.
- [ ] Internal migration playback and obsolete migration artifacts are removed.
- [ ] The public application-supplied SQL migration framework remains unchanged.
- [ ] Focused service tests and applicable fresh-Create and restart scenarios pass.
