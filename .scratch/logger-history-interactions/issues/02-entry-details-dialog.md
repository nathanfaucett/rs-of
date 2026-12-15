# 02: Entry details dialog from the history grid

**What to build:** tapping any Entry image tile or card in a Log's history opens a details dialog over the history, so a user can read a record without editing it. The dialog shows the Entry's time label, its label when the Log has a time-label field, every active field value, full note text without clipping, its images at a readable size, and full captions. The history stays visible behind the dialog, as it does for the Entry editor today.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Work status:** resolved

- [x] Selecting any Entry tile or card in any grouping mode (no grouping, day, week, month) opens the Entry details dialog.
- [x] The dialog shows the time, the time label when present, and every field value with its field label.
- [x] Long note text renders in full; no reveal toggle is needed to read it.
- [x] Images render at a readable size and captions are not truncated.
- [x] The four-control overlay bar (time, label, note toggle, Edit, Delete) is gone from the image tiles; time and label render as a caption line under the image instead.
- [x] The whole tile is the selection target, with a visible focus style for keyboard users.
- [x] Escape, the close control, and the backdrop close the dialog and return focus to the tile that opened it.
- [x] The history behind the dialog stays scrollable-stable and is not pushed or reloaded.

## Comments

Resolved on the integration branch. Verification ran against the dev server with a
fresh browser profile through Playwright: two Meals Entries with photos, then
tile click, card click, Escape focus return, and the mobile viewport, 12 checks
passed. The tile's value list skips the image field, because the tile itself is
the image.

Known follow-up owned by later tickets: the existing browser suite still asserts
the removed tile controls and the note toggle. Titles 03 and 04 change those
flows (entry edit/delete and the Summary dialog), and the suite is updated once
there. Between this commit and those, that suite is red.
