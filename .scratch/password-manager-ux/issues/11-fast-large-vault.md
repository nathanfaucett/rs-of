# 11: Keep a large vault fast

Status: ready-for-agent

Work status: resolved

Blocked by: 09

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A User with 1,000 items can scroll, search, and clear a search without a visible delay.

## Acceptance checks

- [x] The list renders only the rows near the view.
- [x] With 1,000 items, each search change and clear updates in less than 100 ms on the measured machine. Record the machine and result.
- [x] Keyboard use, focus return, and the announced item count still work.
- [x] Row heights still fit long names and phone width.

## Scope and evidence

Clearing a search took 0.8 seconds with 1,000 items. Reuse an existing virtual list library.

## Comments

- The list uses `virtua` (MIT, no runtime dependencies). It measures each row, so row heights stay free. The rows are `listitem` elements with `aria-posinset` and `aria-setsize`, because only some rows are in the page.
- The focused row and the rows next to it stay in the page. The Tab key and Shift+Tab then work before the list scrolls, and focus is not lost when the row is out of the view.
- Close details renders the item row, gives it focus and scrolls to it. The search field gets focus only when the item is not in the results.
- `scrollToIndex` of the library is not used. It repeated its scroll while rows were measured, and moved the list back to the closed item when the User acted fast.
- Time from the input event to the paint of the correct rows, 1,000 logins, 20 samples for each change, 8 changes, production build, headless Chromium 156, AMD Ryzen 7 5800H, load 1.4 to 2.5: slowest median 26 ms and maximum 29 ms at 1280 px, 21 ms and 25 ms at 390 px. Both are for a clear from no results to all items. In an earlier run at load 20, that clear had a median of 93 ms and a maximum of 117 ms.
- `tests/offline.spec.ts` checks 1,000 items at 1280, 390 and 320 px: fewer than 40 rows, announced count, a long name, no row overlap, 60 fast Tab keys, and focus return to a row out of the view. It also checks focus return after a reload at 1280 and 390 px. It has no time limit check, because a loaded machine would fail it.
- Passed after the merge with tickets 07 and 10: lint, check, unit tests (353), offline suite (37), and two popup tests of the extension suite. Screenshots of the list were inspected at 1280 px in light mode and 390 px in dark mode.
- Not run: the other extension tests, sync, share, devices and native-vault suites, Android, Firefox, WebKit, and a screen reader.
