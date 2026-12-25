# 11: Service lifecycle and retirement qualification

**What to build:** Storage service operators can retire, reopen, clean, fence, and restart SQL, KV, and filesystem resources without corrupting active handles or leaving unbounded staging work. See the [spec](../spec.md).

**Blocked by:** 03: PostgreSQL wire service; 05: Redis-compatible KV subset; 07: S3-compatible filesystem content; 08: libSQL query and storage adapter; 10: Durable server replay and scheduling.

**Status:** ready-for-agent

- [ ] Retirement and removal fence live handles and reject unsafe live owners through public lifecycle operations.
- [ ] Reopen existing resources without creating missing resources or silently initializing a stale replacement.
- [ ] Reopen removes abandoned staging and unreferenced revisions while preserving content referenced by current metadata.
- [ ] Ordinary delete and permanent retirement remain separate public behavior.
- [ ] Real restart and cleanup acceptance covers SQL, KV, filesystem metadata, and filesystem content adapters.
