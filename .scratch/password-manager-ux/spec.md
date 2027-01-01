# Make Password Manager safe and fast for daily use

Status: ready-for-agent

Work status: open

Milestones: M2 (offline applications) and M3 (server sync) in the [product goal](../../docs/goal.md)

## Problem Statement

A User wants to replace Bitwarden with an app that works offline, keeps the data on their devices, and lets them choose how it syncs. The local workflow works, but:

- The browser can delete the only copy of a vault. The app does not ask for persistent storage and does not tell the User that no other copy exists.
- Some pages do not open offline, and a reload on an edit page ends on a bare 404.
- Frequent tasks take too many steps. Copying a password needs the item details, and an edit loses the search.
- Sync state is two unlabeled icons, and messages use internal words.
- Sharing asks for an identifier that the app does not show, and accepts every invite at once.

## Solution

Protect the data first, then make daily tasks short, then make sync and sharing clear. A User always knows if a vault is only on this device. Every page opens offline. Copying a password takes one action from the list. Settings groups sync, security, and sharing, and uses words that a User knows.

## User Stories

### Protect the data

1. As a User, I want the app to ask the browser to keep my vault, so that low disk space does not delete it.
2. As a User, I want vault actions to work when the browser refuses that request, so that I can continue.
3. As a User with a local vault, I want to know that this device has the only copy, so that I can make another one.
4. As a User with a local vault, I want that notice to link to export, device sync, and server sync, so that I can act at once.
5. As a User, I want to dismiss that notice, so that it does not block my work.
6. As a User who exports a vault, I want the protected file format first, so that I do not write readable secrets by accident.
7. As a new User, I want to know if my master password is weak, so that I can choose a better one.
8. As a new User, I want a generated passphrase that I can remember, so that I do not lose access to my vaults.
9. As a User with an older short master password, I want it to still unlock my vaults, so that the new rule does not lock me out.

### Work offline and return to my place

10. As an offline User, I want to reload any page, so that the app always opens.
11. As a User who reloads an edit page, I want to unlock and return to that item, so that I do not lose my place.
12. As a User whose vault locked, I want unlock to return me to the page I used, so that I can continue.
13. As a User, I want a page that cannot open to explain why and give me a way back, so that I am not stuck.
14. As a User who opens an item, I want Back to return to the list, so that a phone works as I expect.
15. As a User who edits an item, I want my search, filters, and open item kept, so that I can continue.
16. As a User who saves an item, I want a confirmation, so that I know it is stored.
17. As a User with one vault, I want unlock to open it, so that I do not choose from a list of one.

### Find, copy, and edit items

18. As a User, I want to copy a username or password from the list, so that sign-in is fast.
19. As a User, I want the username, password, and website first in the item details, so that I find them at once.
20. As a User, I want empty sections hidden, so that details are short.
21. As a User, I want to open a website that I saved without `https://`, so that my entry still works.
22. As a User, I want Trash away from the copy actions, so that I do not press it by mistake.
23. As a User who changes a password, I want to enter it once and check it with Show, so that edits are short.
24. As a User, I want a copied password removed from the clipboard when the platform permits it, so that it does not stay there.
25. As a User with 1,000 items, I want the list and search to respond at once, so that a large vault is usable.
26. As a User who imports many items, I want to see progress, so that I know the app still works.

### Understand sync and settings

27. As a User, I want sync status in words, so that I do not guess what an icon means.
28. As a phone User, I want to see sync status outside Settings, so that I notice a problem.
29. As a User, I want sync, security, and sharing in separate sections, so that I find a setting quickly.
30. As a User without a server, I want "Not connected" and not a warning, so that local use looks normal.
31. As a User, I want messages in plain words that tell me what to do, so that I can recover from an error.
32. As a returning User, I want no repeated "Ready for offline use" message, so that it does not cover the page.

### Share a vault

33. As a recipient, I want to see and copy my own sharing ID, so that I can send it to the owner.
34. As an owner, I want a failed invite to keep what I typed, so that I can correct it.
35. As an owner, I want to confirm before I revoke a member, so that I do not remove access by mistake.
36. As a recipient, I want to see who sent an invite, so that I accept only invites I expect.
37. As a recipient, I want to accept one invite at a time, so that I control which vaults I join.

### Accessibility

38. As a keyboard or screen-reader User, I want one page heading, named icon buttons, and correct focus after each change, so that I can use every new control.

## Implementation Decisions

- **Backup is Bitwarden export.** Do not add a backup format, a backup schedule, or a Backup section. Import and export stay under Tools. Local-only notices link to export.
- **Persistent storage.** Vaults already stay in the browser. The app requests persistent storage when a vault is created or opened, so that the browser does not delete them automatically. A refusal does not block use, and Settings shows no storage status.
- **Local-only** means that the vault has no device sync binding and no account link. The dismissal is stored per vault in the existing local settings store. An export does not change this state, because the app cannot confirm that the file was saved.
- **Offline shell.** Every in-app navigation gets the cached app shell, as in Logger. Missing assets still give an error, and a damaged cache is never repaired from a newer deployment.
- **Return after unlock.** The requested page is carried through unlock and accepted only if it is a page of this app. An unknown item opens the vault list with a message. The extension keeps its `index.html` entry.
- **Open item in the URL.** Use the item ID only. Never put item content or search text in the URL. Search and filters stay in memory for the unlocked session and are cleared on lock.
- **Master password.** For a new or changed password, require at least 12 characters and a sufficient result from an established strength library that runs locally. Existing passwords still unlock. Generate a six-word passphrase from the English word list that the SDK already uses.
- **Clipboard.** Clear a copied protected value after 60 seconds or on lock, but only when the app can confirm, without a new prompt or permission, that the clipboard still holds that value. The copy message must state what will happen.
- **Item editor.** Remove the confirmation field for item passwords. Keep it for master and export passwords.
- **Sync status** uses the states that the SDK already reports, plus the number of approved devices. Do not claim that other devices are up to date. This replaces the compact icon-only decision in [Shared app experience](../shared-app-experience/spec.md).
- **Settings** has three sections with their own URLs: Sync and devices, Security, and Sharing.
- **No server.** The app is "Not connected" until the build configures a server or the User saves one. A local development default does not count as configured.
- **Words.** Use "account" and "server", not Room, Storage, Node, Resource, User subject, or identity key, in User-facing text. Domain terms stay in code and technical documentation.
- **Sharing.** Show the owner's sharing ID on an invite. The vault name is not in the current grant contract, so show it only after the vault opens. No HTTP contract changes.
- Shared UI changes stay in the shared UI package and must keep Logger working. Vault, sync, and wire formats do not change.

## Testing Decisions

- Test what a User can see and do. Do not assert private state.
- Main seam: the existing Chromium browser suites against a production build. Use the offline suite for local work, the extension suite for the popup, and the sharing and sync suites with a real Node. No new test seam is needed.
- Use existing component and unit tests only for logic that is slow to reach in a browser, such as password strength and return-page checks.
- Check each changed page at desktop and phone widths, by keyboard, and in light and dark mode.
- Prior art: offline vault reopen, Bitwarden transfer, list scrolling, multi-vault unlock, and two-User sharing tests.

## Out of Scope

- TOTP in any form, including display of imported values. The existing transfer behavior stays.
- Any backup format or feature other than Bitwarden export.
- The device group protocol and the pairing workflow. See [One way to handle devices](../device-groups/spec.md).
- Key file export and the app icon. See [One icon and a portable vault key](../password-manager-key/spec.md).
- Vault health reports, organizations, item-level sharing, email invites, and attachments.
- New platforms and production qualification.

## Further Notes

- Evidence comes from a source review and a Chromium run of the production web build on 2026-12-31, commit `d77fc404d`. The extension, Android, sign-in, sync, and sharing were not run in that review.
- Measured with 1,000 items: import took 26 seconds, and clearing a search took 0.8 seconds.
- During that run, the default signaling server returned 404, so **Add a device** stayed disabled. The device-groups work owns this.
- Update the app README in each ticket that changes a documented workflow.

## Comments
