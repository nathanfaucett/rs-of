# 03: Foreground file freshness

**What to build:** Deliver remote images to an idle Logger browser through the same SDK wakeup path as SQL. See the [spec](../spec.md).

**Blocked by:** [01: Incremental signed-in file sync](../../filesystem-sync-efficiency/issues/01-incremental-signed-in-file-sync.md), [02: Foreground SQL freshness](02-foreground-sql-freshness.md)

**Status:** ready-for-agent

Work status: resolved

- [x] Against a real Node, publish an image from another browser. An idle visible receiver detects it within one check interval and opens it after the successful round.
- [x] An unchanged check starts no filesystem tree walk or file transfer. Use the existing attachment and stay within the same app-session idle budget.
- [x] Verify foreground and reconnect catch-up, coalescing, and stop on sign-out or loss of access. Keep file status and revision checks accurate.


## Comments

- File System and SQL attachments share the SDK session timer. Storage returns an authorized watermark for File System metadata commits and received content. An unchanged watermark skips reconciliation and transfer. The browser keeps its existing attachment and data formats.
- A real Node and Chromium verified idle photo delivery, image bytes after opening, unchanged checks with no file exchange, restore, interrupted transfer recovery, offline merge, and sign-out. Controlled-clock tests covered coalescing, hidden pages, foreground return, reconnect, and loss of access.
- Qualification covers the focused Logger photo workflow. It does not include the full workspace suite or the 100 MiB browser workload.
