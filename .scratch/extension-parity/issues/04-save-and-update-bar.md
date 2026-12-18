Status: ready-for-agent
Work status: open

# 04 — Save and update bar

## User outcome

When I submit a login form with a username and a password, the extension offers to save the
credential. I can name it, choose its folder, or refuse it. When the password of a saved
item changes, the extension offers an update and keeps the old password in the item history.

## Scope

- Detect a login form submit that carries a username and a password.
- Ask the worker whether the vault already holds an item for that site and that user name.
- Show the save bar for a new credential, with the item name, the folder choice, and a
  refuse action.
- Show the update bar for a changed credential, with the site, the user name, and the
  refuse action.
- Write the new or the changed item through the worker, with the vault's normal encrypted
  write path.
- Keep the previous password in the item history on an update. Use the existing history
  feature. No second history model.
- Show a short confirmation after a save or an update.

## Non-goals

- No silent save. Every save and every update needs my choice.
- No save of a password from a page that is not an HTTP or HTTPS page.
- No save of a form field that the fill menu did not detect as a password field.
- No import from a browser password store.

## Acceptance checks

- The extension acceptance seam proves on a local fixture page: a submit shows the save bar;
  an accepted save puts an encrypted item in the vault and the item unlocks with the right
  user name and password; a refused save leaves the vault unchanged; a second submit with a
  changed password shows the update bar; an accepted update keeps the previous password in
  the item history; the fixture page never receives the other items of the vault.
- The extension acceptance suite passes with the real worker and the real content script.

## Dependencies

- 03 (content script) and 01 (worker session).

## Current evidence or qualification limits

- A capture depends on the page's form submit behavior. Pages that submit by script without
  a form are not covered, and the documentation must not claim otherwise.
- The claim is limited to Chromium and local fixture pages.
