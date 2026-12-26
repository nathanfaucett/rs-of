# 03: Foreground file freshness

**What to build:** Deliver remote images to an idle Logger browser through the same SDK wakeup path as SQL. See the [spec](../spec.md).

**Blocked by:** [01: Incremental signed-in file sync](../../filesystem-sync-efficiency/issues/01-incremental-signed-in-file-sync.md), [02: Foreground SQL freshness](02-foreground-sql-freshness.md)

**Status:** ready-for-agent

- [ ] Against a real Node, publish an image from another browser. An idle visible receiver detects it within one check interval and opens it after the successful round.
- [ ] An unchanged check starts no filesystem tree walk or file transfer. Use the existing attachment and stay within the same app-session idle budget.
- [ ] Verify foreground and reconnect catch-up, coalescing, and stop on sign-out or loss of access. Keep file status and revision checks accurate.
