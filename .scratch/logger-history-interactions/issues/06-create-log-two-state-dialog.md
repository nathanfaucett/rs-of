# 06: "Create a Log" two-state dialog

**What to build:** the Create a Log dialog fits a phone screen and opens without a long scroll. It shows a compact template list, one row per template, and a blank-log form one tap away. The dialog header stays fixed while the body scrolls, so the user always sees what dialog they are in and how to leave it.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent
**Work status:** resolved

- [ ] Every template is visible in the list on a 390 px-wide viewport without scrolling the dialog.
- [ ] Each template row shows its icon, name, a short description, and the field labels it starts with.
- [ ] Choosing a template creates the Log from that template and navigates to its history, as today.
- [ ] One control at the end of the list opens the blank-log form with the log name field.
- [ ] The blank-log form creates a named Log and navigates to its history, as today.
- [ ] The dialog title, description, and close control stay fixed while the body scrolls.
- [ ] The dialog has exactly one close control, with the same name as the other dialogs.
- [ ] Creating from the dialog still works with the keyboard only.
