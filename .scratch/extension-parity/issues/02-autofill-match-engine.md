Status: ready-for-agent
Work status: open

# 02 — Autofill match engine

## User outcome

The extension offers my login items for the site I visit, and only for that site. The match
rules are the same rules I already set on my items: domain, host, startsWith, exact, regular
expression, and never.

## Scope

- Build one match engine that takes the current page URL and the decrypted item snapshot and
  returns the candidate login items in a stable order.
- Reuse the existing item URI match rules and the existing search and sort helpers. No
  second match model and no second item model.
- Return item name, user name, and item identity. Never return a secret to a caller that did
  not ask for a fill of that item.
- Rank candidates: exact match first, then host, then domain, then prefix and regular
  expression matches. Put a favorite item first in its group.
- Refuse an ambiguous or unsafe page URL (a non-HTTP page, a blank page) with an empty
  answer, never with a broad item list.

## Non-goals

- No form detection and no field mapping (issue 03).
- No new item kinds and no new match types on items.
- No cross-site matching beyond the existing rules.

## Acceptance checks

- The unit seam proves, with table tests: every match type accepts its own URLs and refuses
  the others; a case difference in the host does not widen the match; a subdomain matches
  the domain rule; a regular expression rule cannot match an unrelated host; a `never` rule
  returns nothing; the ranking order is stable for equal rules.
- The extension acceptance seam proves a fixture page with one matching item shows that item
  in the menu, and a fixture page with no matching item shows an empty state.
- The unit suite and the extension acceptance suite pass.

## Dependencies

- 01 (worker session) for the snapshot source.

## Current evidence or qualification limits

- The item schema already carries URI rules with match types. The rules exist only as data;
  the matching code is new.
- Tests stay in the unit seam. No real site is tested, so this says nothing about
  real-world site forms.
