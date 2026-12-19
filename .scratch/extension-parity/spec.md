Status: ready-for-agent
Work status: resolved

# Browser extension parity for Password Manager

Milestone link: M4 — additional resource and client support. It advances the north-star
workflow step "The User signs in from another browser and can unlock the restored vault with
its existing password" on a second browser surface.

## Problem Statement

I keep my passwords in Password Manager. The Chrome extension opens my vault in a small
popup and stops there. When I open a website with a login form, the extension does nothing:
it does not offer my username and password, it does not fill the form, it does not offer to
save a new password, it does not update a changed password, and it locks the vault only when
I close the popup. I must copy each password by hand. I want the same quality that a mature
password manager extension gives me: the vault unlocks once, the extension understands the
pages I visit, and it fills, saves, updates, and locks without me moving data by hand.

## Solution

The Chrome extension becomes a real browser extension with three working surfaces, not only
an action popup:

1. A **background service worker** owns the unlocked vault session, the decrypted item
   snapshot, the auto-lock timer, and every sync event. The popup becomes a thin client of
   the worker. Fill and save requests come from web pages to the worker, never from the
   page directly to the vault.
2. A **content script** on each page finds login form fields, shows an in-page fill menu,
   fills fields on my choice, and shows a save bar when I submit a form with a username and
   a password that my vault does not yet hold.
3. The **action popup** keeps the full application (vault list, create, restore, generator,
   settings) and adds quick search and one-click fill for the current tab.

The existing vault core does all cryptographic and storage work. The extension adds the
browser surfaces, the match logic, and the message protocol. Sign-in and Storage
synchronization keep their current contracts. The extension does not change the vault
format, the item schema, or the sync protocol.

## User Stories

1. As a User, I want my unlocked vault to stay available while I browse, so that I unlock
   the vault once and not once per page.
2. As a User, I want the extension to detect a login form on a page, so that I get a fill
   offer without opening the popup.
3. As a User, I want the in-page menu to show my matching items for that site, so that I
   choose the right credential fast.
4. As a User, I want the extension to fill the username field and the password field with
   one choice, so that I sign in without typing.
5. As a User, I want the fill to work when the page uses autocomplete hints, so that the
   extension finds the right fields on ordinary sites.
6. As a User, I want the extension to fill fields that the page renders after load, so that
   a slow form does not defeat the fill.
7. As a User, I want the extension to submit the form for me when the site allows it, so
   that the login finishes in one action.
8. As a User, I want a save bar when I submit a new username and password, so that the
   credential goes into my vault without a manual copy.
9. As a User, I want to name the new credential and choose its folder in the save bar, so
   that my vault stays organized.
10. As a User, I want to refuse the save offer, so that a throwaway or test password stays
    out of my vault.
11. As a User, I want an update offer when a site password changes, so that my vault entry
    follows the change.
12. As a User, I want to keep the old password in the item history when an update happens,
    so that I can return to the previous password.
13. As a User, I want the fill menu to match items by the site URI rules I already set
    (domain, host, prefix, exact, regular expression), so that one item can serve several
    sites and no item serves an unrelated site.
14. As a User, I want the extension to offer the generator when I fill a password-creation
    field, so that I make a strong password instead of typing a weak one.
15. As a User, I want the generated password to go into the new item when I accept the save
    offer, so that my vault matches what I typed on the site.
16. As a User, I want an icon badge on the toolbar that shows the number of matching items
    for the current tab, so that I see that a fill is available before I open the popup.
17. As a User, I want a keyboard shortcut for the fill menu and for the generator, so that
    I work without the mouse.
18. As a User, I want a context menu entry that generates a password into the field under
    my cursor, so that I can fill any field on any page.
19. As a User, I want the vault to lock after my chosen inactivity time, so that an
    unattended browser does not expose my secrets.
20. As a User, I want the auto-lock timer to extend when I work, so that a long session is
    not cut in the middle of a task.
21. As a User, I want the vault to lock when the browser session ends, so that nothing
    survives a browser restart.
22. As a User, I want an explicit lock action in the popup, so that I end my session at
    once.
23. As a User, I want the vault to lock when the extension worker is suspended or
    terminated, so that no plaintext secret survives on disk.
24. As a User, I want the extension to ask for my master password again after a lock, so
    that only I unlock my vault.
25. As a User, I want the popup to show my items with the same search and sort as the full
    application, so that I find an item in a small window.
26. As a User, I want quick fill from the popup for the current tab, so that I do not need
    the in-page menu.
27. As a User, I want to open the full application in a browser tab from the popup, so that
    I can use every feature that does not fit a popup.
28. As a User, I want to sign in to my Sync Server from the extension, so that my vault
    synchronizes from the browser surface I use.
29. As a User, I want my encrypted vault history to upload and restore through Storage, so
    that two browsers converge.
30. As a User, I want my offline edits to merge after I reconnect, so that I keep work made
    without a network.
31. As a User, I want the extension to keep vault credentials out of plaintext storage,
    logs, and messages a page can read, so that my vault data stays protected.
32. As a User, I want the extension to ask for no broad host permission that it does not
    need, so that I can trust the install.
33. As a User, I want the in-page UI to work on pages with a strict Content Security
    Policy, so that a protected site does not break the fill.
34. As a User, I want the extension to update cleanly after a new version install, so that
    my vault and my settings survive the update.
35. As a User, I want an existing encrypted backup to import into the extension, so that I
    can move a vault from the web application to the extension.
36. As a User, I want the extension to work on Chromium browsers, so that I install it on
    my everyday browser.
37. As a maintainer, I want one test seam that loads the real unpacked extension in a real
    browser, so that worker, content script, popup, and page behavior is tested as one
    system.
38. As a maintainer, I want unit coverage of the URI match logic, the form detection logic,
    and the message protocol, so that the hard rules are tested without a browser.
39. As a maintainer, I want the offline extension suite and the real local Sync Server
    suite to run as separate steps in the required Extension acceptance job.
40. As a maintainer, I want the storage model decision to be explicit, so that the web
    application store and the extension store do not confuse each other.
41. As a User, I want my direct device sync Rooms to keep working from the extension, so
    that my devices converge the same way.
42. As a User, I want the extension to show sync status, so that I know when the vault is
    current.

## Implementation Decisions

### Extension surfaces

- The extension becomes a Manifest V3 extension with three surfaces: a background service
  worker of module type, one content script per page, and the existing action popup.
- The background service worker owns all vault access. The popup and the content script
  never open the vault databases themselves. They ask the worker.
- The popup stays the full existing application. It gains a thin client layer for unlock
  state, quick search, and quick fill. The full application stays available in a browser
  tab for the rest.
- The content script draws its own in-page UI in a shadow root, so that page CSS and a
  strict page Content Security Policy cannot break it or read it.

### Session and key custody

- The unlocked vault key stays in worker memory. It is a non-extractable key by design, so
  it cannot leave the vault handle.
- The vault master password, unlocked vault keys, and decrypted vault items are not
  persisted in plaintext or logged. A page does not receive vault data through extension
  messages; an explicit fill writes only the selected values into the selected fields.
- Auto-lock uses the existing lock settings (1, 5, 15, 30 minutes, or browser session). The
  worker uses a timer and a one-shot Chromium alarm for timed lock and checks the deadline
  on wake. Browser-session mode schedules no alarm: a periodic alarm can keep the worker
  alive and delay the eviction that ends this session. The tested Chromium alarm minimum
  and delivery limits are documented in the application README.
- Worker suspension or termination ends the session. The in-memory key is then gone. The
  next fill request receives a locked answer and the in-page menu shows the unlock prompt.
- "Browser session" keeps its stored meaning. On the extension surface it maps to "lock
  when the worker is evicted", because the worker is evicted after a period of inactivity.
  The application documentation must state this mapping.

### Vault data and compatibility

- The vault format, the vault schema, and the item schema do not change. Autofill reads the
  current login items as they are.
- No new item kinds are added. Autofill serves login items only. Secure notes have no form
  to fill.
- The extension store and the web application store stay separate. The browser gives the
  extension origin its own storage, and copy-free sharing is not possible. An encrypted
  backup export and restore stays the supported bridge between the two surfaces. The
  documentation must say this plainly.
- No migration tool is built in this spec. The project is unreleased, so behavior can
  change without a compatibility shim.

### Match and fill logic

- The match engine reuses the existing item URI match rules: domain, host, startsWith,
  exact, regular expression, and never. It returns candidates for one page URL, and it
  never returns an item whose rule does not match.
- Field detection uses ordinary form signals: input types, autocomplete tokens, field
  names and identifiers, and the form's password field. Detection runs in the content
  script. The content script sends field descriptors, never field values, to the worker,
  except on an explicit save request.
- A fill carries only the values that the chosen item and the chosen fields allow. The
  content script writes them into the page. The content script clears its own references
  after the write.
- A save request carries the submitted username and password, the page URL, and the form
  descriptors. The worker decides whether the vault already holds the item, and the worker
  writes the item. An update keeps the previous password in the item history.
- The message protocol is validated with the project's schema library at every boundary.
  Unknown messages, oversized messages, and messages from a non-extension sender are
  refused.

### Sign-in and synchronization

- Sign-in from the extension uses the platform authorization flow in an extension-safe way:
  a full-page tab of the application, or the external authorization flow of the browser when
  the implementation chooses that route. The redirect target must be an extension page. The
  worker saves the Sync Server URL and OIDC client state in extension-origin IndexedDB.
  This includes the PKCE verifier keyed by OAuth state during sign-in and the token response (access,
  ID, and refresh tokens when issued) after the callback. These values are not encrypted by
  the vault and are not accessible to content scripts. Sign-out removes the saved session.
  This persistence does not permit plaintext storage of vault credentials.
- Storage synchronization keeps its current contract. The browser SQL facade and the
  application SDK own exchange, publication, recovery, and reconciliation. The extension
  adds no second sync model and no second identity model.
- Sync wake events on the extension surface are worker events: a local commit, an alarm
  wake, a worker message, and a browser start. The SDK wakes on page focus in a normal tab;
  a service worker has no focus event, so the extension must not promise focus-driven wake
  behavior.
- The SDK does not poll and does not renew in the background. The extension must not add
  polling.
- Direct device sync Rooms keep working. The durable one-Room-per-vault binding and the
  peer identity store already work in a browser origin. The extension uses them unchanged.

### Permissions and manifest

- The permission list stays minimal. Expected set: local storage, unlimited storage,
  alarms, context menus, the identity permission only if the external authorization flow
  is chosen, and tab or active tab access for current-tab fill. Broad host permissions are
  a non-goal; the content script runs on the pages the user visits, and the install names
  the permission set.
- The manifest keeps the WebAssembly allowance that the SQL WASM bundle needs.
- The extension icon badge shows the number of matching items for the current tab.

## Testing Decisions

A good test observes browser behavior only. It does not reach into the internals of the
worker, the content script, or the vault core. A test proves what a user sees: what the page
shows, what the page contains after a fill, what the vault holds after a save, and when the
vault locks.

Two existing seams carry all tests. No new seam type is introduced.

1. **Extension acceptance seam (the high seam).** The existing extension suite loads the
   real unpacked extension in real headless Chromium, with the real background worker and
   the real content script, against local fixture pages with real login forms. This suite
   proves the whole system: unlock in the popup, a fill on a page, a save on submit, an
   update on a password change, auto-lock after the chosen deadline, lock on worker
   termination, and a re-unlock after a lock. Prior art: the current extension acceptance
   suite, which already launches an unpacked extension and checks vault create and unlock.
   Where a test needs a Sync Server, it uses the same real local composition that the
   existing synchronized acceptance suites use, and it inspects only ciphertext.
2. **Unit seam.** The project's existing unit suite covers pure logic: the URI match engine,
   the form detection rules on fixture DOM, and the message protocol validation. Prior art:
   the existing unit tests beside the vault modules and the item search tests. No test
   asserts a stored key, a decrypted value, or an internal timer; it asserts observable
   results and refused malformed input.

Browser or synchronization behavior does not pass on unit tests alone. Any change to fill,
save, lock, or synchronization behavior needs the extension acceptance seam, and any change
to synchronized behavior needs the real-backend seam.

## Out of Scope

- Production qualification claims beyond the tested Chromium surface. This work qualifies
  the extension behavior it tests and nothing else.
- New item kinds, credit card autofill, identity autofill, and passkeys or WebAuthn.
- TOTP code generation in the first slice. The item schema already stores a TOTP secret;
  code generation and code fill is later work with its own issue.
- Import from other password managers, browser password import, and browser sync of browser
  cookie data.
- Enterprise, organization, and single sign-on policy.
- Native desktop and mobile extension surfaces.
- A web application and extension surface that share one vault store by copy-free means.
- Continuous remote delivery, durable replay, or background polling.
- Full-page behavior on sites that block extensions by policy.

## Further Notes

- The reference application is a development reference application and not a qualified
  production password manager. This spec moves the browser extension surface of that
  reference application to a tested autofill quality. The qualification statement in the
  application documentation must name the tested surface and limit claims to it.
- The extension acceptance suite must join CI. CI today builds the extension but never
  loads it. A broken extension must fail the build.
- The popup size, the in-page menu layout, and the save bar layout are design work. The
  popup keeps the existing small-window layout. The in-page UI must not look like a page
  element of the host site, so that a user can tell the extension UI from the site.
- Copy behavior stays unchanged: no automatic clipboard clear. The save bar and the fill
  menu show no secret in their chrome.
- The stale application-level CI check (npm based, package lock based) is not part of this
  spec and must not be extended. The workspace toolchain owns extension checks.
- The item history feature already keeps previous passwords. An update through the save bar
  must use it instead of adding a second history model.

## Comments

Implemented and verified on unpacked Chromium. Two clean profiles exchanged a vault through
a direct Room, and a separate suite verified Storage sync against a real local Node. The
update check used an unpacked build from `main`, not a store update. Form heuristics are
qualified on local fixtures only; save prompts do not survive document navigation.
