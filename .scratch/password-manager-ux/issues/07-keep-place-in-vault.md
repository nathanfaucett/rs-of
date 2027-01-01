# 07: Keep the User's place in the vault

Status: ready-for-agent

Work status: resolved

Blocked by: 02

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

Opening an item adds it to browser history. Back closes it. After an edit, the search, filters, and open item are still there, and the app confirms the save.

## Acceptance checks

- [x] On a phone, Back from item details shows the list, not the previous section.
- [x] After save or cancel, the previous search, folder, type, and order are kept.
- [x] After save, the item details open and a confirmation is shown and announced.
- [x] A reload of an open item returns to it after unlock.
- [x] The URL contains the item ID only. Lock clears the search and filters.
- [x] Focus returns to the item in the list when details close.

## Scope and evidence

Today an edit clears the search, closes the item, and shows no confirmation.

## Comments

- The open item is `/vault?item=<id>`. The next item, a new item, or the editor of a different item takes the place of an open item in history, so one Back closes the details.
- `leave-page.ts` goes back only if the previous history entry is the target and belongs to the same page load. Without the Navigation API it replaces the page, and one more Back can be necessary.
- Filters are in memory for each unlocked vault handle. Lock and vault switch discard them.
- A folder change and **Refresh** no longer close the details. The result of an action shows above open details, so a failed Move to Trash is visible on a phone.
- `tests/offline.spec.ts` "the vault keeps its place" checks all acceptance checks at 1280 and 390 px, plus a missing item and a failed Move to Trash. "Announced" means that the message has the `status` role. No screen reader was used.
- Passed after the merge with 13 tickets: lint, check, unit tests (351), 12 offline tests and 4 extension tests related to this change, docs check.
- Not run: the full offline and extension suites after the merge, and the devices, sync, share, and native-vault suites. Shared steps for the save address changed in `tests/real-backend.ts` and `tests/native-vault-setup.ts`. Also not run: dark mode inspection, Android, Firefox, WebKit.
