# 11: Deliver running-app browser notifications

**What to build:** A user can explicitly enable per-browser reminders and receive best-effort browser notifications while Logger is running. Denied or unsupported permission leaves logging and in-app reminder information intact.

**Blocked by:** 10 — Configure optional Reminder Schedules

**Status:** ready-for-agent

## Scope and non-goals

- Add an explicit permission request and per-browser notification enablement.
- Deliver one notification per scheduled occurrence while the application is running, prevent duplicates after late timers or reloads, and create no backlog for closed periods.
- Recalculate timers on startup, schedule changes, focus, and visibility restoration.
- Keep permission and delivery state origin-local; synchronized Reminder Schedule configuration must not enable notifications in another browser.
- Do not add Web Push, native notifications, closed-browser alarms, exact timing guarantees, or server-side scheduling.

## Acceptance checks

- [ ] A user can enable notifications from an explicit action and is shown unsupported, default, granted, denied, or already-enabled states clearly.
- [ ] Granted permission delivers a browser notification at the scheduled occurrence while Logger is running.
- [ ] Denied or unsupported permission still shows the next reminder in the UI and does not affect Entry creation.
- [ ] The same occurrence is not delivered twice after a late timer, reload, or focus event.
- [ ] No notifications are delivered for occurrences that happened while Logger was closed.
- [ ] Notification enablement and last-delivered occurrence state remain local to each browser and are not synchronized as Log configuration.
- [ ] Timer wakeups recalculate from the public schedule interface after app start, schedule edit, time-zone edit, focus, and visibility change.
- [ ] Controlled-clock browser tests cover permission states, duplicates, next-occurrence display, and Entry independence; focused check, lint, and build pass.

## Evidence and qualification limits

This qualifies best-effort notifications only while Logger is running in the exercised browser. Background throttling may delay timers. Operating-system notification presentation, closed-browser delivery, exact alarms, and other browser engines are not qualified.

## Comments

- Work status: in progress. `reminders/reminder-service.svelte.ts` + `reminders/notifications.ts` implement the explicit permission request, per-browser origin-local enablement and last-delivered state, one notification per occurrence (no duplicates after late timer/reload/focus, no backlog for closed periods), and timer recalculation on startup, schedule edit, focus, and visibility change. Denied/unsupported keeps the next-reminder UI and does not affect Entry creation. Schedule config is synchronized as Log data but never enables notifications in another browser.
- Remaining: controlled-clock browser tests for permission states, duplicate suppression, and next-occurrence display (spec: browser Notification adapter, not OS presentation).
