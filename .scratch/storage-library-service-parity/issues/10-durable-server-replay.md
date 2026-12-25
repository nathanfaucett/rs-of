# 10: Durable server replay and scheduling

**What to build:** A library or service restart resumes scheduled SQL, KV, and filesystem reconciliation without relying on local-only change notifications or replaying committed work twice. See the [spec](../spec.md).

**Blocked by:** 09: Synchronization limit and recovery enforcement.

**Status:** ready-for-agent

- [ ] A restart retains pending reconciliation or remote wakeup work across its public library or service interface.
- [ ] A fresh session reconciles inventory and applies only missing batches after reconnect or restart.
- [ ] Earlier committed work is not re-applied as a new commit.
- [ ] Interrupted, canceled, and uncertain exchanges retain explicit retry or terminal resolution state.
- [ ] Real restart acceptance covers SQL, KV, and filesystem exchange scheduling separately.
