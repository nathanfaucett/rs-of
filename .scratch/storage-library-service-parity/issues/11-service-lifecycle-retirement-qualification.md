# 11: Service lifecycle and retirement qualification

**What to build:** Library and service operators can retire, reopen, clean, fence, and restart SQL, KV, and filesystem resources without corrupting active handles or leaving unbounded staging work. See the [spec](../spec.md).

**Blocked by:** 10: Durable server replay and scheduling.

**Status:** ready-for-agent

- [x] Retirement and removal fence live handles and reject unsafe live owners through public lifecycle operations.
- [x] Reopen existing resources without creating missing resources or silently initializing a stale replacement.
- [x] Reopen removes abandoned staging and unreferenced revisions while preserving content referenced by current metadata.
- [x] Ordinary delete and permanent retirement remain separate public behavior.
- [x] Real restart and cleanup acceptance covers SQL, KV, filesystem metadata, and filesystem content adapters.
