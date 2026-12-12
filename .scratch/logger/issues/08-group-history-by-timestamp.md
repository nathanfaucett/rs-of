# 08: Group Entry history by timestamp

**What to build:** A user can view a Log as an ungrouped chronological history or grouped by day, week, or month. Grouping and time-zone changes alter only presentation; they never rewrite Entry records.

**Blocked by:** 01 — Create and reopen a local Diary Log

**Status:** ready-for-agent

## Scope and non-goals

- Add a Log IANA time zone defaulting to the creating browser's zone.
- Add saved default grouping, temporary view overrides, and configurable first weekday.
- Derive groups from occurrence instants through the domain/read-model interfaces.
- Do not add generated group entities or identities, summaries, reminder schedules, streaks, or cadence state.

## Acceptance checks

- [x] Ungrouped history orders Entries by occurrence instant.
- [x] Day, week, and month views place Entries in buckets derived from occurrence instants in the Log time zone.
- [x] Weekly history respects the configured first weekday.
- [x] A temporary override changes only the current view; the saved Log default remains unchanged until the user edits it.
- [x] Changing grouping or Log time zone performs no Entry create, update, or delete operation and preserves occurrence instants.
- [x] Entries with identical timestamps and entries outside any reminder cadence remain visible in every grouping mode.
- [x] Domain tests cover month lengths, leap years, week starts, and daylight-saving transitions; public-UI tests cover grouping and reload.
- [x] Grouped history survives synchronization and clean restore when those capabilities are present; focused check, lint, and build pass.

## Evidence and qualification limits

This ticket qualifies timestamp-based presentation only. It does not add Summary records, notifications, closed-browser behavior, or medical and dietary analysis.

## Comments

- Work status: resolved on `logger`. Day/week/month/ungrouped grouping derives from Entry occurrence timestamps in `domain/grouping.ts` (`groupHistory`); covered by `domain/grouping.test.ts` (part of the 52/52 domain suite) and the history view in `routes/(app)/logs/[id]/+page.svelte`.

- Current work status: resolved on `logger`.
- Offline Chromium verifies all four views, saved defaults after reopen, and time-zone presentation without rewriting occurrence instants. A regression check verifies June stays June in New York. Real-Node Chromium verifies clean restore into the correct Meals day group.
