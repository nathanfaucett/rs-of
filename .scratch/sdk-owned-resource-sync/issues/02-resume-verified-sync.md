# 02: Resume sync from a verified binding

**What to build:** A User with a verified binding can activate sync without choosing a Resource again. The SDK owns the transport and scheduling; Password Manager shows status and offers retry and detach. See the [spec](../spec.md).

**Blocked by:** [01: Connect local data to Storage](01-guarded-first-upload.md).

Status: ready-for-agent

- [ ] Read the new binding after reload and use it only for the exact verified Installation, Storage destination, User subject, and Application. Malformed active metadata blocks sync. Do not support prior formats.
- [ ] A restored login does not activate sync. After explicit activation, run an initial exchange and react to same-runtime commits, network reconnect, or explicit retry. No Resource ID is needed in the UI or Application sync interface.
- [ ] Serialize work on the same replica. Detach, sign-out, and context replacement stop new work and fence late results. Close releases transport and listeners without closing the caller-owned database or erasing data.
- [ ] Test SDK lifecycle races and the real-backend UI with a binding made by first upload. Verify repeated encrypted sync and local use after detach. Do not claim continuous remote delivery or two-Device convergence.
