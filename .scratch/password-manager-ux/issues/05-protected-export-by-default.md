# 05: Export a protected file by default

Status: ready-for-agent

Work status: resolved

Blocked by: None

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

Export starts with password-protected Bitwarden JSON. A User must choose an unencrypted format and see a clear warning before download.

## Acceptance checks

- [x] Export opens with the protected format selected.
- [x] JSON and CSV exports show a visible warning that names the risk.
- [x] Import still starts with a format that suits a normal Bitwarden export.
- [x] A protected file from vault A imports into a new vault B, offline.

## Scope and evidence

The two pages share one form, so set the default by mode. No file format change.

## Comments

Export starts with password-protected JSON. JSON and CSV show a warning below the format field. Import still starts with plain JSON.

CSV export now checks one rule at a time for all items. Before, it stopped at the first refused item, and random item IDs set the order. This made `transfers Bitwarden JSON` fail about 1 in 4.

Evidence (Linux, Chromium):

- `transfers Bitwarden JSON` checks the two defaults, the JSON and CSV warnings, and a protected file from one vault into a new vault in a clean profile, offline. It failed before the change. It then passed 12 of 12 repeats with one worker.
- New unit test `gives the same reason to refuse CSV export for any item order`. It failed before the change.
- `test:offline`: 17 passed with one worker. An earlier run with the default workers on an overloaded machine (load 70 on 16 cores) had 7 failures, and the repeats of the transfer test also failed.
- `test:extension -g "password-protected Bitwarden"`: 1 passed.
- `lint`, `check`, `test` (343 tests) and `pnpm check:docs` passed.
- After the final merge, `lint`, `check` and the transfer test passed. Two full unit runs on the loaded machine had 3 and 2 failures of 348 in vault key and folder tests. The second run's failures were timeouts. Those three files then passed alone (30 tests), one file at a time.
- Screenshots at desktop and phone widths, in light and dark mode. The format was changed by keyboard.

Not run: the other extension tests, the sharing, sync, device and native vault suites, Firefox and WebKit, and the released Bitwarden client harness.
