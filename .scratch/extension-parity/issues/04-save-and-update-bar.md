Status: ready-for-agent
Work status: resolved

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

- Local Chromium acceptance covers an explicit save with a name and folder, refusal, encrypted backup and vault reopen, password update with history, and isolation from unrelated vault items.
- The save bar needs a trusted user submit of a detected same-origin POST login form and stays in the submitting document. The extension does not stop navigation or carry pending offers across it. A submit does not prove that the site accepted the login.
- The claim is limited to local Chromium fixtures. Sites that navigate during login, logins without a form submit, real-world sites, and other browsers are not qualified.
