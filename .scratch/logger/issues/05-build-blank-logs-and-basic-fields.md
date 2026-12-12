# 05: Build blank Logs and edit basic fields

**What to build:** A user can start with a blank Log, edit Log settings, configure basic fields, and use the resulting dynamic Entry form. Existing Entries remain readable when labels and display configuration change.

**Blocked by:** 01 — Create and reopen a local Diary Log

**Status:** ready-for-agent

## Scope and non-goals

- Add blank Log creation and Log name/configuration editing.
- Add a field editor for short text, multiline text, boolean, date, time, date-time, and existing image fields.
- Support labels, help text, required state, defaults, and display order through stable field identities.
- Do not add number fields, choice fields, field type mutation, permanent field deletion, grouping, summaries, or reminders.

## Acceptance checks

- [x] A user can create a blank Log, configure supported fields, and record Entries through the generated form.
- [x] Every supported field type has externally tested validation and display behavior.
- [x] Label, help text, default, required state, and order changes appear in new and edited Entry forms without rewriting stable field identities.
- [x] Existing Entry values remain associated with their fields after label and display-order changes.
- [x] Adding a required field does not make historical Entries unreadable; validation applies to new and edited Entries.
- [x] Image-field configuration uses the SQL metadata and offline-first File System content contract when image support is present.
- [x] Log and field configuration survives offline reload and uses validated structured data in SQL.
- [x] Public-UI tests cover configuration, Entry CRUD, reload, and validation failures; focused check, lint, and build pass.

## Evidence and qualification limits

This ticket establishes only the listed basic field types. Number units, choice options, safe archiving, and field type replacement are delivered separately. Synchronization of newly added field types is covered when the synchronization ticket is already available and again in final integration.

## Comments

- Work status: resolved on `logger`. Blank and Diary Logs with text fields and Entry CRUD are implemented (`domain/log.ts`, `domain/entry.ts`, `store/logger.ts`, routes under `routes/(app)/logs`). Covered by domain vitest (52/52) and the offline Playwright suite (3/3), including blank-Log edit/delete offline.

- Current work status: resolved on `logger`.
- Production Chromium covers every basic field type, defaults, help text, required changes, order changes, stable identities, historical values, offline persistence, and validation failures. Validation now comes from the Logger domain instead of browser `required` inheritance.
