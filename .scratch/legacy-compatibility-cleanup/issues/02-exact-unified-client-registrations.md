# 02: Require exact unified OAuth Client registrations

**What to build:** Unified Create provisions the current Storage introspection audience from the start and requires exact retained OAuth Client registrations on restart. No retained-client upgrade occurs.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] Fresh Create registers every required current Client audience and scope correctly.
- [ ] Current registrations survive restart without changes to IDs, secrets, scopes, or audiences.
- [ ] A registration missing the current introspection audience is rejected without mutation.
- [ ] The old upgrade branch, positive upgrade test, and obsolete restart guidance are removed.
- [ ] Focused owner tests and the applicable fresh-Create browser path validate current behavior.
