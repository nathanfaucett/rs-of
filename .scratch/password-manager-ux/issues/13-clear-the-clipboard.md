# 13: Clear copied secrets from the clipboard

Status: ready-for-agent

Work status: resolved

Blocked by: 08

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A copied password leaves the clipboard after 60 seconds or on lock, when the platform lets the app check it safely.

## Acceptance checks

- [x] The app clears only a value that it copied and that is still on the clipboard.
- [x] If the app cannot check without a new prompt or permission, it leaves the clipboard unchanged.
- [x] The copy message says whether the value will be cleared.
- [x] A username copy is not cleared.
- [x] The supported result for web, extension, Linux, and Android is recorded in the README.

## Scope and evidence

Browser clipboard reads can need permission and focus. Check each platform first. If none can do this safely, report that and close the ticket without a partial feature.

## Comments

- Web: the app clears only if the site already has the `clipboard-read` permission. It never asks. Without focus, it checks again on return. After lock it keeps a digest only, not the value.
- Linux: the Tauri clipboard plugin reads and clears. The app window gets two new capabilities, read text and write text. The User sees no prompt.
- Extension and Android: not cleared. The README gives the reasons.
- At copy time the app checks that it can read the value back. If not, the message says "Not cleared automatically."
- `typed-items.spec.ts` checks 60 seconds, lock, a username, text from another source, and no read without permission. `clipboard.test.ts` checks focus return, a new copy, and removed permission.
- Linux debug build, Xvfb X11 and headless GNOME 50 Wayland, manual harness: cleared after 60 seconds and on lock; a username and text from another app stayed.
- Passed: lint, check, docs check, Rust format and Clippy, extension suite (30, 1 skipped). Unit tests: 336 before the merge. After the merge, full runs had 2 and 3 timeouts at a load average near 60; those files passed when run again.
- Offline suite (16): no single run passed in full. With one worker, 13 passed. The two new clipboard tests needed a write grant in their setup, and "failed callback" timed out. All three passed in a rerun.
- Not run: an Android build or device, the Linux release packages, KDE and other Wayland desktops, Firefox, WebKit, devices, share, sync and native suites.
