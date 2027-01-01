# 20: Show the offline-ready message once

Status: ready-for-agent

Work status: resolved

Blocked by: None

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A User sees "Ready for offline use" when the app first becomes ready, not on every load.

## Acceptance checks

- [x] The message appears once for a browser profile.
- [x] Update, missing asset, and setup failure messages still appear each time they apply.
- [x] Notifications do not cover the main action or search field at desktop or phone width.
- [x] Logger still shows correct offline messages.

## Scope and evidence

The message appeared on every load and covered the search field.

## Comments

- Each app records the first readiness notice in local storage (`<app>.offline-ready`). Update, missing asset, and setup failure notices do not use this record. Browser tests in both apps load the page twice for each of these states. The update test simulates a waiting worker.
- The shared notification stack is now at the bottom of the window, above the mobile bar. While it is open, `#main-content` gets scroll room, so a control at the end of a page stays reachable. This also applies to Logger and Management.
- A Chromium test shows a notification at 1280x720 and 390x664 and checks that a pointer reaches the master password form, search, **New item**, and **Create item**. Screenshots at both widths were checked, one light and one dark.
- After the merge, the ticket tests pass in both apps. Two vault crypto unit tests timed out in the full Password Manager run on a loaded machine; both files pass when run alone. Before the merge, the extension, Logger offline, and Logger history suites passed.
- Not run: devices (signaling binary was missing), share, and sync suites; Management browser tests; full offline suite after the merge.
