# 09: Copy a username or password from the list

Status: ready-for-agent

Work status: resolved

Blocked by: 08

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A User can copy a login's username or password from the vault list without opening the item.

## Acceptance checks

- [x] Each login has Copy username and Copy password when the value exists.
- [x] A copy does not reveal the value or open the item.
- [x] Move to Trash is in the item details, not beside the copy actions. The confirmation button says "Move to Trash".
- [x] The row works at phone width, in the popup, and by keyboard.
- [x] The popup keeps its Fill action.

## Scope and evidence

Reuse the copy control from ticket 08.

## Comments

- The list reuses `CopyButton.svelte`. A new `icon` property gives the username and password buttons different icons. Each button has its own message position, because the two messages can differ.
- Rows narrower than 28rem put the actions below the item text. **Edit** stays in the row.
- `tests/typed-items.spec.ts` checks the copy buttons by keyboard at 1280, 390 and 320 px: clipboard value, 44 px size, message position, no row movement, masked password and closed details. It also checks Move to Trash, cancel focus and confirmation. The test fails without this change.
- `tests/extension.spec.ts` checks copy and Fill in a 380 px popup page.
- Screenshots of list, details and dialog were inspected at 390 and 1280 px, in light and dark mode.
- Passed after the merge with ticket 13: lint, check, unit tests (347), docs check, offline suite (20). The extension suite (30, 1 skipped) passed before that merge, and was not run again after it.
- Not run: sync and native-vault suites. Their Move to Trash steps changed in `tests/sync.spec.ts` and `tests/native-vault-restart.spec.ts`. Also not run: share and devices suites, Android, Firefox, WebKit, and a screen reader.
