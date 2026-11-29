# 06: Make unsupported sync fail explicitly

**What to build:** Browser callers get an explicit unsupported result for KV or filesystem replication instead of a fake Resource or false success. See the [spec](../spec.md).

**Blocked by:** None (can start immediately).

Status: ready-for-agent
Work status: resolved

- [x] Remove fake KV Resource creation and no-op sync paths. Calls that remain exposed for unsupported replication fail explicitly and never report a synced state.
- [x] Keep real local KV and filesystem operations, real remote filesystem operations, and existing native replication unchanged. Do not route KV or filesystem replication through SQL or add a replacement stub.
- [x] Test rejection at the exposed interface and verify affected working paths with existing tests and filtered build, lint, and type checks. Update package guidance to distinguish remote file operations from replication. This ticket does not qualify browser KV or filesystem replication.

## Comments

Resolved on `sdk-owned-resource-sync`. Unsupported calls reject before token exchange or network access. Browser KV and filesystem replication remain unsupported and unqualified.
