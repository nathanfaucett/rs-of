Status: ready-for-agent
Work status: resolved

# 03 — Content script form detection and fill

## User outcome

On a page with a login form, the extension finds the username and password fields and shows
a small in-page menu with my matching items. I choose one, and the form fills.

## Scope

- Add the content script that runs on the pages I visit.
- Detect login forms with ordinary signals: input types, autocomplete tokens, field names
  and identifiers, and the presence of a password field. Detect again after the page renders
  more fields.
- Send field descriptors to the worker. Field descriptors never carry field values, except
  on an explicit save request.
- Draw the in-page menu in a shadow root, so page CSS cannot break it and a strict page
  Content Security Policy cannot block it. The menu must not look like a page element of the
  host site.
- Fill on choice: write the username and the password into the detected fields, set the
  field events that pages listen for, and clear the script's own references after the write.
- Offer the form submit after a fill, only when the site allows a scripted submit.
- Show an unlock prompt in the menu when the vault is locked.
- Show the matching item count on the toolbar icon badge for the current tab.

## Non-goals

- No save bar and no update offer (issue 04).
- No generator inside the menu (issue 05).
- No credit card, identity, or passkey fill.
- No page behavior on sites that block extensions by policy.

## Acceptance checks

- The extension acceptance seam proves on local fixture pages: a menu appears on a standard
  login form; choosing an item fills the username field and the password field; the filled
  page contains no extension secret in its URL or its title; a form that renders its fields
  after load still gets a menu; a locked vault shows the unlock prompt; the badge shows the
  matching count.
- The unit seam proves the detection rules on fixture DOM: username before password,
  password field with no username, two forms on one page, an autocomplete-hinted form, and a
  page with no form.
- The extension acceptance suite and the unit suite pass.

## Dependencies

- 01 (worker session) and 02 (match engine).

## Current evidence or qualification limits

- Form detection is heuristic. The fixture pages are local. This issue claims nothing about
  real-world sites, and the documentation must say so.
- The claim is limited to Chromium.
