# 02: Foreground SQL freshness

**What to build:** Bring remote SQL edits into an open idle browser through an authorized, low-cost SDK wakeup. See the [spec](../spec.md).

**Blocked by:** [01: Named browser SQL capacity](../../database-sync-capacity/issues/01-named-browser-sql-capacity.md)

**Status:** ready-for-agent

- [ ] In a real Node Password Manager test, write from another browser. While the receiver stays visible and idle, detect the change within one check interval and show it after the successful round.
- [ ] An unchanged check starts no history exchange. Reuse a scoped change signal where available. If periodic checks are needed, limit idle work to one check per minute per active app session.
- [ ] Retain existing local commit and browser wakeups. Check on reconnect and foreground return. Stop on sign-out, detach, or loss of access. Preserve the SDK attachment call.
