# 07: Keep the User's place in the vault

Status: ready-for-agent

Work status: open

Blocked by: 02

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

Opening an item adds it to browser history. Back closes it. After an edit, the search, filters, and open item are still there, and the app confirms the save.

## Acceptance checks

- [ ] On a phone, Back from item details shows the list, not the previous section.
- [ ] After save or cancel, the previous search, folder, type, and order are kept.
- [ ] After save, the item details open and a confirmation is shown and announced.
- [ ] A reload of an open item returns to it after unlock.
- [ ] The URL contains the item ID only. Lock clears the search and filters.
- [ ] Focus returns to the item in the list when details close.

## Scope and evidence

Today an edit clears the search, closes the item, and shows no confirmation.

## Comments
