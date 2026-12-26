# 10: Durable server replay and scheduling

**What to build:** A library or service restart resumes scheduled SQL, KV, and filesystem reconciliation without relying on local-only change notifications or replaying committed work twice. See the [spec](../spec.md).

**Blocked by:** 09: Synchronization limit and recovery enforcement.

**Status:** ready-for-agent

- [x] A restart retains pending reconciliation or remote wakeup work across its public library or service interface.
- [x] A fresh session reconciles inventory and applies only missing batches after reconnect or restart.
- [x] Earlier committed work is not re-applied as a new commit.
- [x] Interrupted, canceled, and uncertain exchanges retain explicit retry or terminal resolution state.
- [x] Real restart acceptance covers SQL, KV, and filesystem exchange scheduling separately.
