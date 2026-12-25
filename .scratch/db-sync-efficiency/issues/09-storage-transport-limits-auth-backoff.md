# 09: Align Storage transport limits, reduce per-frame auth checks, and add retry backoff

**What to build:** Storage WebSocket SQL limits match SQL protocol limits, frame receipt avoids doubling authorization round-trips while keeping strict revocation fencing, browser SQL sync backs off on errors and avoids redundant handshakes, and native runtime configuration coalesces bursts with jittered backoff. See the [spec](../spec.md).

**Blocked by:** 02: Wire per-peer selected sync into native SQL and KV replication.

**Status:** ready-for-agent
**Work status:** resolved

- [ ] Storage WebSocket SQL upgrade limits (`max_message_size`, `max_frame_size`, `max_session_bytes`) align with SQL protocol limits (1 MiB frame, 64 MiB default session) and reject oversized frames before unnecessary buffering.
- [ ] WebSocket and native peer `receive()` paths perform one authorization check after frame receipt instead of checking both before and after reading; pre-send and pre-apply checks (including under the writer lock) and immediate policy-invalidation fencing remain enforced.
- [ ] `watchSqlSync` applies bounded exponential backoff with jitter on repeated errors, stops cleanly on abort, and reuses an authorized token/session across steps within one reconcile sequence where compatible with Storage intent checks.
- [ ] `StorageReplicationRuntime` replaces the flat 100 ms initial retry loop with jittered backoff, coalesces rapid catalog wakeups, and scopes `configure()` work to changed Resources/peers where feasible instead of re-authorizing the entire peer × Resource matrix on every wakeup.
- [ ] Storage server and SDK tests verify oversized frame rejection, revocation fencing with single post-receive auth call counts, `watchSqlSync` retry backoff and abort cleanup, and coalesced runtime configuration.
