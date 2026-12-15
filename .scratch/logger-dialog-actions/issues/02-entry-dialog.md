# 02: New and Edit Entry in a dialog

**What to build:** A User records a new meal or changes an existing one in a
dialog over the Log history. The day card and its photos stay visible while the
User works, and the record appears in place after the save.

**Blocked by:** None.

**Status:** ready-for-agent

Work status: resolved

## Scope and non-goals

Host the existing `EntryForm` in a `Dialog` on the history page for both create
and edit. Replace the `Add Entry`, `Add First Entry`, and row `Edit` actions with
buttons that open the dialog, and delete the `/logs/[id]/entries/new` and
`/logs/[id]/entries/[entryId]/edit` routes. The dialog uses the page's
`LogController`, so no second read of the Log happens. Do not change EntryForm
validation, the Summary card flow, the delete confirmation, or the store.

## Dependencies

None. `EntryForm` already takes `onsubmit` and `oncancel`, so only a host
component and two state values are new.

Prior art: the review in `of/.tmp/modal-page-review/logger.md`, the inline
Summary card on the history page, and the Create User dialog in the management
app.

## Acceptance checks

- [x] Add Entry, Add First Entry, and Edit open the same dialog with the right title and submit label.
- [x] Saving an Entry closes the dialog and the history behind it refreshes with the new or changed record.
- [x] Cancel, Escape, and the backdrop close the dialog without saving.
- [x] Editing an existing Entry keeps its photo, caption, notes, and time, and the time-label field follows a time change.
- [x] The entry routes no longer exist.

## Current evidence and qualification limits

`apps/logger/src/lib/ui/EntryDialog.svelte` hosts `EntryForm` and calls
`controller.createEntry` or `controller.updateEntry`. `apps/logger/src/routes/(app)/logs/[id]/+page.svelte`
holds the open flag and the edited Entry id, and opens the dialog from the
header, the empty state, the image tile, and the row actions.

Browser validation on the local dev server proved: a new Entry saved with a
photo and closed the dialog; the day card showed the photo, time, time label,
caption, and notes; an edit changed the time and the label followed; Escape
closed the dialog without saving.

Browser validation found one defect: the dialog kept its form mounted after
close, so the next open showed the previous draft. Both dialogs now unmount
their body while closed.

The Playwright workflows changed with the flow: every "New Log", "Add Entry",
and "Edit" action is now a button, and each successful save waits for the
dialog to close before the next step. That wait is the save-complete signal,
because the dialog closes only after the SQL commit resolves.

The production-build offline Playwright workflow passes (28 tests). The
devices workflow passes (5 tests). Native camera and physical Device checks are
outside this work.
