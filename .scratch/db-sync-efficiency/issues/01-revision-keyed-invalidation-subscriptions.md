# 01: Replace blob event streams with revision-keyed invalidation subscriptions

**What to build:** A Node running SQL or KV stores publishes compact, revision-keyed invalidations instead of retaining full raw blobs and historical change logs in memory. Subscribers wait on coalesced wakeups without losing pending notifications, detect ring eviction gaps cleanly, and keep working across idle periods without exiting or spinning. See the [spec](../spec.md).

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent
**Work status:** resolved

- [x] Shared B-tree change subscriptions expose coalesced wakeups that keep wakers alive across repeated pending polls and select pending `ChangeWork` by monotonic commit revision rather than queue index.
- [x] More than 128 commits before consumption, new subscriptions, clones, oversized commits, and unknown keys return `All` gap fallback without skipping commits or stalling; dropping unacknowledged work preserves it for retry, and acknowledging advances only the captured watermark.
- [x] Redb publishes mutation invalidations (including table drops and excluding net no-ops) without copying full value blobs or discarding computed invalidations; IndexedDB emits one notification per commit; KV commit emits compact key/generation invalidations without reading full document histories into memory; in-memory SQL uses the same invalidation-only contract.
- [x] Native Storage runtime policy watchers and per-Resource workers consume coalesced wakeups instead of exiting on empty batches or spinning with yield loops.
- [x] Database design documentation matches the implemented subscription API and contract; obsolete blob-event paths are removed without compatibility shims.
- [x] Focused tests cover ring wraparound, pending-poll wakeups, unacknowledged retry, table drops, net no-ops, single-emit commits, and runtime idle survival.
