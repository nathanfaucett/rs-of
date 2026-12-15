# 02: Entry details dialog from the history grid

**What to build:** tapping any Entry image tile or card in a Log's history opens a details dialog over the history, so a user can read a record without editing it. The dialog shows the Entry's time label, its label when the Log has a time-label field, every active field value, full note text without clipping, its images at a readable size, and full captions. The history stays visible behind the dialog, as it does for the Entry editor today.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] Selecting any Entry tile or card in any grouping mode (no grouping, day, week, month) opens the Entry details dialog.
- [ ] The dialog shows the time, the time label when present, and every field value with its field label.
- [ ] Long note text renders in full; no reveal toggle is needed to read it.
- [ ] Images render at a readable size and captions are not truncated.
- [ ] The four-control overlay bar (time, label, note toggle, Edit, Delete) is gone from the image tiles; time and label render as a caption line under the image instead.
- [ ] The whole tile is the selection target, with a visible focus style for keyboard users.
- [ ] Escape, the close control, and the backdrop close the dialog and return focus to the tile that opened it.
- [ ] The history behind the dialog stays scrollable-stable and is not pushed or reloaded.
