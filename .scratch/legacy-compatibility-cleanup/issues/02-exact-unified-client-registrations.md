# 02: Require exact unified OAuth Client registrations

**What to build:** Unified Create provisions the current Storage introspection audience from the start and requires exact retained OAuth Client registrations on restart. No retained-client upgrade occurs.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Work status:** resolved

- [x] Fresh Create registers every required current Client audience and scope correctly.
- [x] Current registrations survive restart without changes to IDs, secrets, scopes, or audiences.
- [x] A registration missing the current introspection audience is rejected without mutation.
- [x] The old upgrade branch, positive upgrade test, and obsolete restart guidance are removed.
- [x] Focused owner tests and the applicable fresh-Create browser path validate current behavior.

## Comments

Resolved. Current Client registrations are exact and include Storage introspection from fresh Create. Final fresh-Create/restart and guarded synchronization passed. Unified unit compilation remains limited by the existing selection_snapshot arity mismatch.
