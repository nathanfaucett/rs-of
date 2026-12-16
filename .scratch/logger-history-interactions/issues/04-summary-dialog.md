# 04: Summary dialog replaces the inline form

**What to build:** creating, editing, and reading a Summary happens in a dialog opened from the group header, the same way an Entry works. The inline Summary Card form and the inline confirmation pair are removed, so a Summary never pushes the surrounding group around while it is edited.

**Blocked by:** 03 (Entry edit and delete with the shared confirmation dialog)

**Status:** ready-for-agent
**Work status:** resolved

- [x] The group header action opens a Summary dialog for creating a Summary at that group's first instant.
- [x] Editing a Summary opens the same dialog with the Summary's current time and text.
- [x] The dialog shows the existing Summary values when opened from a Summary card.
- [x] Delete on a Summary uses the shared confirmation dialog and leaves the group unchanged when declined.
- [x] Saving a new or edited Summary closes the dialog and refreshes the group behind it.
- [x] The inline "New Summary" Card and the inline "Delete this summary?" pair no longer render anywhere.
- [x] Summary text always renders in full in its card, with no reveal toggle.
- [x] Escape, the close control, and the backdrop close the dialog without saving.
