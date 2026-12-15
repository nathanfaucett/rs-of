# 03: Entry edit and delete with the shared confirmation dialog

**What to build:** editing and deleting an Entry happens from inside the Entry details dialog, and deletion asks for confirmation in a shared confirmation dialog that names the record it will remove. The inline two-step delete confirmation inside the tile overlay is deleted. The confirmation dialog is built so the same component serves later callers.

**Blocked by:** 02 (Entry details dialog from the history grid)

**Status:** ready-for-agent
**Work status:** resolved

- [ ] The details dialog exposes Edit and Delete actions alongside the record's values.
- [ ] Edit opens the existing Entry editor inside the dialog; saving refreshes the record and closes the dialog.
- [ ] Delete opens a confirmation dialog that names the affected record, has a danger-styled confirm action and a decline action, and closes on Escape or the backdrop with no change to the record.
- [ ] Confirming deletion removes the Entry, its history position, and its referenced Attachment content.
- [ ] The inline "Delete this entry?" confirm/cancel pair no longer renders anywhere in the history.
- [ ] The confirmation dialog's focus handling matches the other dialogs: focus moves in on open and returns to the invoking control on close.
- [ ] A delete that fails shows a recoverable error and leaves the record in place.


## Comments

Durable deletion intent, cleanup retry, post-commit failure reporting, and late-image handling are the tracked follow-up work in `.scratch/logger-recovery` (issue 01).
Resolved on the `logger-history-interactions` integration branch. Verified on desktop and on a 390x844 mobile viewport.