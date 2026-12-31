# 14: Enter an item password once

Status: ready-for-agent

Work status: resolved

Blocked by: None

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A User creates or changes a login with one password field and checks it with Show.

## Acceptance checks

- [x] The editor has no confirmation field for an item password.
- [x] Generate fills the field and shows the value.
- [x] A changed password still goes to the history.
- [x] Master password and export password fields still need confirmation.

## Scope and evidence

Delete the confirmation state and its save check. Do not only hide the field.

## Comments

The editor, its workflow state and its save check no longer have a confirmation. Generate now uses only the field's own value.

Evidence (Linux, Chromium):

- New offline test `enters an item password once and keeps the old one in the history`. It failed before the change. It covers Show and Generate by keyboard, desktop and phone widths, and the history.
- `test:offline`: 14 passed. This includes the master password mismatch and the export password confirmation field.
- `test:extension`: 30 passed, 1 skipped.
- `test:sync -g "restores encrypted vault history"`: 1 passed. It uses the changed login helpers.
- `lint`, `check` and `test` (331 tests) passed.

Not run: the other sync tests, the sharing, device and native vault suites, and a visual check in dark mode. The master password and export password forms did not change.
