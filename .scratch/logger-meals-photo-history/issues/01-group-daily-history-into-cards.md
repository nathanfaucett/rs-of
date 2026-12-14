# 01: Group daily history into cards

**What to build:** A User viewing any day-grouped Log sees one accessible card per day containing all Entries, photos, notes, Summaries, and existing actions for that day. Meals receives the requested daily photo history through this shared behavior. Records remain separate and editable.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

Work status: open

## Scope and non-goals

Move the visual card boundary from individual Entries to the existing day group. Preserve newest-first ordering, equal-timestamp Entries, occurrence-time and Log-time-zone grouping, captions, pending-image states, archived values, Summaries, and Entry actions. Leave week, month, and ungrouped presentation unchanged. Do not add a Template ID, infer Templates from Log names, merge records, or change persistence and synchronization.

## Dependencies

None. Reuse the existing history groups and attachment read path.

## Acceptance checks

- [ ] Two Entries and a Summary on one wall date appear in one day card, while an Entry on another wall date appears in a separate day card.
- [ ] Each day card contains its Entries' photos, captions, notes, occurrence times, and Edit and Delete actions; equal-timestamp Entries remain separately visible.
- [ ] Day membership continues to use occurrence instants in the Log time zone, not Attachment creation timestamps.
- [ ] Day and Entry ordering remains newest first, and changing the Log time zone rederives presentation without rewriting records.
- [ ] Week, month, and ungrouped views retain their current presentation and behavior.
- [ ] The existing production-build offline Playwright workflow creates the history through public UI controls, verifies the day cards and their contents, and confirms the same result after offline reload.
- [ ] Existing history and attachment regression checks pass without new lower-level test seams.

## Current evidence and qualification limits

The existing grouping calculation and browser workflows already cover day buckets and Log-time-zone behavior. The current history view renders one card per Entry. The review did not run the suites or change implementation; this ticket must establish the new card-level browser evidence.
