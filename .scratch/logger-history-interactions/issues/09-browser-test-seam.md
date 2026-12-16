# 09: Browser test seam for the reworked interactions

**What to build:** one browser test seam that proves the reworked interaction model end to end in the existing Logger Playwright suite, plus a new mobile project at 390x844 so the viewport-specific fixes are asserted in a real mobile browser. Each earlier ticket verifies its own slice through this suite during its work; this ticket is the cross-cutting end-to-end pass that keeps the suite honest about the whole flow.

**Blocked by:** 01, 03, 04, 05, 06, 07, 08

**Status:** ready-for-agent
**Work status:** resolved

- [x] A new spec file in the Logger application's existing Playwright suite covers: tapping a tile opens the record details dialog, edit and delete with confirmation, the Summary dialog, the "Create a Log" list and blank states, the grouping override marker and restore, and the Log card menu.
- [x] A new mobile project runs that spec at a 390x844 viewport with touch enabled, so the mobile Attachment row layout, the Create a Log fit, and the tile hit sizes are asserted in a mobile browser.
- [x] The mobile project asserts the remove button's box stays inside its Attachment row's box, the way the defect was measured.
- [x] A desktop project runs the same spec so each behavior holds on both viewports.
- [x] The new spec follows the existing suite's idioms: role- and name-based queries, templates created through file choosers, assertions on dialog, button, region, and heading roles.
- [x] The suite runs against the production preview build with the service worker active, the way the offline spec proves its behavior.
- [x] No unit-test seam is added for these changes.
