# 09: Add timestamped Summaries

**What to build:** A user can add summary text at an occurrence timestamp in any Log, edit or delete it, and see it with the containing day, week, month, or chronological history view without data migration when grouping changes.

**Blocked by:** 08 — Group Entry history by timestamp

**Status:** ready-for-agent

## Scope and non-goals

- Add Summary create, read, edit, and confirmed delete operations with stable identities, Log identity, occurrence instant, and text.
- Display Summaries with the group containing their occurrence instant and chronologically when ungrouped.
- Allow multiple Summaries in one display group.
- Do not make Summaries part of generated display groups, migrate them when grouping changes, couple them to Entries, or implement automatic summaries.

## Acceptance checks

- [x] A user can add, edit, and delete a Summary from history and see the change immediately.
- [x] A day Summary appears in that day's grouped view and retains its timestamp in week, month, and ungrouped views.
- [x] Changing grouping or Log time zone never rewrites, moves, hides, or deletes Summary records.
- [x] Multiple Summaries in one group remain visible and editable.
- [x] Meals-style acceptance records several Entries on one day, adds a Summary, and switches among day, week, month, and ungrouped views without Entry or Summary changes.
- [x] Summaries survive offline reload, synchronization, restore, and offline merge when those capabilities are present.
- [x] Public-UI and domain grouping tests cover Summary placement; focused check, lint, and build pass.

## Evidence and qualification limits

Summaries are standalone timestamped records, not properties of a transient view group. This ticket does not qualify reminder or notification behavior.

## Comments

- Work status: resolved on `logger`. Timestamped Summaries are implemented in the store (`store/logger.ts`: `listSummaries`, `createSummary`) on validated domain types; summaries keep their occurrence instants across grouping and time-zone changes. Domain vitest 52/52 includes summary placement.

- Current work status: resolved on `logger`.
- Offline Chromium covers Meals with multiple Entries and a Summary across all history views and reopen, including text and timestamp edits and confirmed deletion. Real-Node Chromium restores the Summary into the correct day group and merges Summaries created independently while both profiles were offline.
