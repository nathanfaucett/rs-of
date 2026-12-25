# 02: Wire per-peer selected sync into native SQL and KV replication

**What to build:** An established native Storage peer editing one SQL Logical Row or one KV key synchronizes only that changed row or key instead of triggering full-store discovery, manifest exchange, and inventory exchange. See the [spec](../spec.md).

**Blocked by:** 01: Replace blob event streams with revision-keyed invalidation subscriptions.

**Status:** ready-for-agent
**Work status:** resolved

- [x] The native Storage replication runtime keeps one independent, unmerged change subscription per `(peer, Resource)` relationship and recreates it on peer connect, reconnect, restart, or selection reset.
- [x] Captured SQL invalidations flow through `HistorySession` into selected SQL discovery, and captured KV invalidations flow through the KV `Database` facade into selected KV discovery; production paths no longer hardcode `All`.
- [x] First sync with a peer, reconnect/restart, catalog or dependency invalidation, and ring gaps fall back to `All`; once reconciliation succeeds, only the captured watermark is acknowledged so concurrent commits remain pending.
- [x] Local empty selection still participates in negotiation when triggered by a remote wakeup or explicit reconciliation.
- [x] Operation-count and native replication tests verify single-row SQL edits and single-key KV edits avoid full-store discovery scans and recover cleanly to `All` after gaps or reconnects.
