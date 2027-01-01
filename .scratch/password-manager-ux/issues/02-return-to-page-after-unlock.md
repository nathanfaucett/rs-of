# 02: Return to the requested page after unlock

Status: ready-for-agent

Work status: resolved

Blocked by: None

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A User who reloads a page or whose vault locks can unlock and continue on the same page. Today a reload of an edit page shows only "404 Vault not available", online and offline.

## Acceptance checks

- [x] Reload on an edit page asks for the master password, then opens the same item.
- [x] A protected page opened while locked returns after unlock. Trash, import, and export are included.
- [x] If the item or vault does not match, the vault list opens with a message.
- [x] A return address outside the app is ignored.
- [x] Any unexpected page error uses the app layout and gives a link to the vault and Settings.
- [x] A discarded draft is not restored after a lock.

## Scope and evidence

With more than one vault, the User still chooses the vault first. The extension keeps its `index.html` entry; test in-session navigation there.

## Comments

2026-12-31: `src/lib/shared/state/return-page.ts` in `apps/password-manager` owns the mechanism. `unlockPage()` gives the unlock address with the current page in `?return=`. `returnPage()` accepts only a page of this app, or gives `/vault`. An item that is not in the chosen vault opens the item list with an "Item not found" message.

Evidence: `offline.spec.ts` covers reload, lock, draft, wrong vault, refused addresses, unknown page, and render failure. `extension.spec.ts` covers lock and return in one window. The full offline suite passed (12), and the extension suite passed (30, 1 skipped). Unit tests passed (306). Lint, check, and `check:docs` passed.

Not run: sync, share, devices, and native-vault suites. The error page was not checked at phone width or in dark mode.
