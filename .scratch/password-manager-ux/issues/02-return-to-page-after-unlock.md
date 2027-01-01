# 02: Return to the requested page after unlock

Status: ready-for-agent

Work status: open

Blocked by: None

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A User who reloads a page or whose vault locks can unlock and continue on the same page. Today a reload of an edit page shows only "404 Vault not available", online and offline.

## Acceptance checks

- [ ] Reload on an edit page asks for the master password, then opens the same item.
- [ ] A protected page opened while locked returns after unlock. Trash, import, and export are included.
- [ ] If the item or vault does not match, the vault list opens with a message.
- [ ] A return address outside the app is ignored.
- [ ] Any unexpected page error uses the app layout and gives a link to the vault and Settings.
- [ ] A discarded draft is not restored after a lock.

## Scope and evidence

With more than one vault, the User still chooses the vault first. The extension keeps its `index.html` entry; test in-session navigation there.

## Comments
