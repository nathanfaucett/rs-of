# 02: Foreground SQL freshness

**What to build:** Bring remote SQL edits into an open idle browser through an authorized, low-cost SDK wakeup. See the [spec](../spec.md).

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

Work status: resolved

- [x] In a real Node Password Manager test, write from another browser. While the receiver stays visible and idle, detect the change within one check interval and show it after the successful round.
- [x] An unchanged check starts no history exchange. Reuse a scoped change signal where available. If periodic checks are needed, limit idle work to one check per minute per active app session.
- [x] Retain existing local commit and browser wakeups. Check on reconnect and foreground return. Stop on sign-out, detach, or loss of access. Preserve the SDK attachment call.


## Comments

The real-Node Chromium test verified that an unchanged check opens no history exchange and that a visible, idle Password Manager receives another browser's edit on the next check. It also verified that Storage omits an unknown Resource and rejects an unauthenticated check. The SDK scheduler test verified batching, the one-minute interval, hidden pages, and detach. No data migration or SQL wire change is required.
