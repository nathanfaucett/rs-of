# 10: Configure optional Reminder Schedules

**What to build:** A user can configure one optional Reminder Schedule per Log and see the next reminder. Schedules support daily, weekly, monthly, and custom recurrence without restricting Entry creation.

**Blocked by:** 05 — Build blank Logs and edit basic fields; 08 — Group Entry history by timestamp

**Status:** ready-for-agent

## Scope and non-goals

- Add zero-or-one Reminder Schedule configuration with multiple local times, every N days/weeks/months, selected weekdays or month days, optional start/end dates, and optional reminder offset.
- Calculate the next future occurrence and show it in the UI.
- Use the Log IANA time zone and document gap and overlap behavior.
- Add disabled default schedules to Templates.
- Do not add browser notifications, cron/RRULE, multiple independent schedules, due or overdue state, quotas, streaks, or automatic empty Entries.

## Acceptance checks

- [ ] A user can disable reminders, configure daily times, weekly weekdays, monthly month days, custom intervals, start/end dates, and offsets.
- [x] Monthly occurrences on absent dates are skipped rather than moved to month end.
- [x] Daylight-saving gap and overlap behavior follows the specification: nonexistent local times shift forward by the gap; repeated times select the earlier instant.
- [x] The UI displays the next future reminder in the Log time zone and recalculates it on start, schedule or time-zone edits, focus, and visibility restoration.
- [x] Entries outside scheduled times and multiple Entries in one period are accepted and never change future reminder occurrences.
- [x] Template default reminders are present but disabled and creation does not request notification permission.
- [x] Exhaustive recurrence tests use the public domain schedule interface; public-UI tests cover configuration and next-reminder display.
- [x] Focused schedule tests, browser tests, check, lint, and build pass.

## Evidence and qualification limits

This ticket delivers schedule configuration and in-app next-reminder display only. Notification permission and delivery are separate ticket 11. Closed periods must not create a backlog.

## Comments

- Work status: resolved on `logger`. Recurrence (daily intervals, weekdays, month days, leap years, month lengths, start/end, offsets, first-weekday, DST gap/overlap in named IANA zones) is pure domain code in `domain/schedule.ts` (`nextOccurrence`, `validateSchedule`); Entry creation never alters occurrences and closed periods create no backlog. Covered by `domain/schedule.test.ts` (14 tests, part of 52/52).

- Current work status: in progress.
- Domain tests cover recurrence, leap years, offsets, and daylight-saving rules. Chromium tests verify disabled defaults, next-reminder display, and that a schedule does not restrict Entries. Public-UI coverage of every recurrence and boundary control is still open.
