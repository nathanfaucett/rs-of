# 05: Log card actions and metadata

**What to build:** the Logs list helps a user pick and manage a Log without opening it. Each Log card shows how many Entries it holds and when the last one was added, and exposes Rename and Delete from a card menu. Deleting a Log uses the shared confirmation dialog.

**Blocked by:** 03 (Entry edit and delete with the shared confirmation dialog)

**Status:** ready-for-agent
**Work status:** resolved

- [x] Each Log card shows the Entry count and the date of the most recent Entry; an empty Log reads as empty rather than showing a broken date.
- [x] Rename is reachable from the Log card menu and saves immediately or through a small form.
- [x] Renaming from the card updates the card, the sidebar, and the Log's history header.
- [x] Delete is reachable from the same menu and confirms in the shared confirmation dialog, naming the Log and its record count.
- [x] Deleting a Log removes its Entries, Summaries, and Attachment content.
- [x] Declining the confirmation leaves the Log and its records intact and closes the dialog.
- [x] The card menu is keyboard reachable and closes on Escape or an outside tap.
- [x] The empty state still offers the create actions when no Log exists.


## Comments

Durable attachment-content cleanup after the record transaction is the tracked follow-up work in `.scratch/logger-recovery` (issue 01).
Resolved on the `logger-history-interactions` integration branch. Verified on desktop and on a 390x844 mobile viewport.