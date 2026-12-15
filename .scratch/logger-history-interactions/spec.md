Status: ready-for-agent

The related Logger recovery specification expands this work to cover durable Attachment deletion and Room restart. Its acceptance checks must pass before the affected history tickets are resolved.

# Logger history interaction model

## Problem Statement

Logger shows a Log's records as a stream of image tiles and cards. Four actions
(time, note toggle, Edit, Delete) sit in a semi-transparent bar pinned over the
bottom of every image tile, and Delete confirms itself inline inside that same
bar. The result: on a phone each tile is about 160 px tall and carries roughly
40 px of controls, the confirmation sentence overflows, and the note text hides
behind a toggle that resets when the user navigates. A user who wants to read
what an Entry says, see all of its values, or safely remove it must use a tiny
overlay control. There is no way to read an Entry at all without opening the
editor, and no way to zoom or open an image.

The Entry editor is a proper modal, but the Summary editor is an inline Card
that pushes the surrounding group around it, and the "Create a Log" gallery is
one tall scrolling panel that hides most templates and the blank-log form below
the fold on small screens. Deleting an Entry, a Summary, or a Log, and starting a
new sync chain, all use the same inline two-step idiom instead of a dialog.

The grouping control sits alone inside a full-width bordered card in every
history view, duplicates the default grouping setting, and its override is
transient with no visual indication that it is temporary. Logs themselves have
no actions: no rename, no delete, no entry count, no last-entry date.

One confirmed defect belongs to this work: in the Entry editor on a phone, an
existing Attachment row overflows its row, so the "Remove image" button renders
off-screen and cannot be reached. Imported images cannot be removed on mobile.

## Solution

Rework the Log history interaction model so that touching a record opens a
record. The image grid becomes a view surface, not a control surface.

- Every tile and card in a Log's history is one click target. Selecting a record
  opens an Entry (or Summary) details dialog over the history: the record's time
  label, all field values, images at readable size, and the actions Edit and
  Delete. The history stays visible behind the dialog, as it does today for the
  Entry editor.
- The details dialog is the single place to read and to change a record. Edit
  reuses the existing editor inside the same dialog. Delete confirms inside the
  same dialog with a danger-styled confirm step that names the record it will
  remove, and closes on decline with no state change.
- The image overlay bar and its four icon controls disappear. Time and label
  render as a compact caption below each image instead of over it. Notes no
  longer hide behind a toggle: the details dialog shows them always.
- Summary create and edit use the same dialog pattern as Entry, opened from the
  group header action. The inline Card form is deleted.
- Every delete confirmation (Entry, Summary, Log) uses one confirmation dialog
  shared by the app, with the same copy structure and the same focus and key
  behavior as the existing dialogs.
- "Create a Log" splits into two views inside its dialog: a compact template
  list (one row per template: icon, name, short description, field chips) and a
  blank-log form. On a phone, the template list fits without scrolling and the
  blank form is one tap away. The header stays fixed while the body scrolls.
- The grouping control moves into the results header as an inline labeled select
  beside a result count, not a card. The history view shows a clear "temporary"
  marker while an override is active and restores the Log's default on reload.
- Logs gain a per-card menu with rename, and delete behind the shared
  confirmation. Each Log card also shows entry count and last-entry date.
- Attachment rows in the Entry editor stop overflowing: the row constrains the
  thumbnail width, the metadata column shrinks, and the remove button always
  stays inside the row and reachable on a 390 px-wide viewport.

The result is a photo-first grid that reads like a gallery, one predictable
dialog for every destructive action, and identical interaction patterns for
Entries, Summaries, and Logs.

## User Stories

1. As a Logger user, I want to tap an image in a Log's history and see the whole
   Entry it belongs to, so that I can read every field without editing anything.
2. As a Logger user, I want a record's time and label as text under its image
   instead of over it, so that the photo stays unobstructed.
3. As a Logger user, I want Delete to ask for confirmation in a dialog that
   names the record, so that I cannot destroy a record by a mis-tap on a small
   control.
4. As a Logger user, I want to cancel a deletion and return to the record with
   no change, so that a mistaken delete costs me nothing.
5. As a Logger user, I want a Summary to open and save in the same kind of
   dialog as an Entry, so that the two record types behave the same way.
6. As a Logger user, I want the history to stay visible behind the details
   dialog, so that I keep my place in the Log.
7. As a Logger user, I want text notes visible without a reveal toggle, so that
   I do not have to expand each record to read it.
8. As a Logger user, I want to remove an image I already imported while I edit
   an Entry on my phone, so that the editor is usable on a small screen.
9. As a mobile Logger user, I want the template list to fit on one screen and
   the blank-log form one tap away, so that creating a Log does not require
   scrolling past five templates.
10. As a Logger user, I want the dialog header, description, and close button to
    stay fixed while the body scrolls, so that I can always see what dialog I am
    in and how to leave it.
11. As a Logger user, I want one clearly named close control per dialog, so that
    two identical glyphs do not mean different things.
12. As a Logger user, I want the grouping choice as a small labeled control in
    the history header, so that it reads as a view filter and not a page
    section.
13. As a Logger user, I want a visible marker while my grouping override is
    active, so that I know the Log's saved default is different and will return.
14. As a Logger user, I want to rename a Log from its card, so that I do not have
    to open Log Settings for a name fix.
15. As a Logger user, I want to delete a Log from its card with a confirmation,
    so that I can remove a Log I no longer keep.
16. As a Logger user, I want each Log card to show how many entries it holds and
    when the last one was added, so that I can pick a Log without opening it.
17. As a Logger user, I want the full text of a caption and of a note to be
    readable, so that long text is not cut off with no way to see the rest.
18. As a Logger user, I want an image to open at a larger size, so that I can
    inspect a photo that matters to the record.
19. As a Logger user, I want every dialog reachable and dismissable with the
    keyboard, so that I can record without a pointer.
20. As a Logger user, I want the same tile and card layout in every grouping
    mode, so that switching grouping does not change how a record behaves.
21. As a Logger user, I want the history to show the Log's reminder state and a
    short empty state when it has no records, so that I know what this Log tracks
    and how to start.
22. As a Logger user, I want a sync-chain restart to confirm in the same dialog
    style as record deletion, so that a destructive sync action is not a plain
    inline button.
23. As a Logger user, I want Settings to keep showing one sync status block, not
    the same three statuses twice, so that status is not repeated across the
    header and the page.
24. As a Logger user, I want disabled device-setup actions to explain what I must
    do first, so that a disabled button is not a dead end.
25. As a Logger user who records with a screen reader, I want every record action
    to have a clear name, so that the dialog and its actions are announced.

## Implementation Decisions

- Record reading moves into a dialog owned by the Log history view. One dialog
  component serves Entry details and Summary details; the existing Entry editor
  and the Summary form render inside it for their edit state. The dialog reads
  from the same controller state the view already uses, so no new store seam is
  introduced.
- The image grid stops owning record actions. Grid tiles render an image plus a
  compact caption line (time label and record label). The whole tile is the
  selection target. Group headers keep their single "Add Summary" style action;
  tile controls move into the details dialog.
- One shared confirmation dialog, built on the existing dialog primitive in the
  design system, with a danger confirm action, the affected record named in the
  copy, and Escape, backdrop, and a secondary decline button. Entry deletion,
  Summary deletion, Log deletion, and sync-chain restart all use it.
- The notes-reveal toggle and the persisted open-text state are removed; text
  always renders in the record card or in the details dialog.
- "Create a Log" becomes a two-state dialog: a template list state and a
  blank-log state, reached by one button at the end of the list. The dialog
  header is fixed; only the body scrolls.
- The grouping control becomes a labeled select in the history results header,
  next to a result count. An active override shows a marker with a restore
  action. The Log's saved default grouping stays in Log Settings; the history
  control writes only the temporary override.
- Log cards gain a small menu with Rename and Delete. Rename opens a small form
  (inline in the card or in a dialog, implementation choice). Delete uses the
  shared confirmation. Cards show entry count and the last entry date from data
  the view already has.
- Attachment preview rows in the Entry editor get a fixed thumbnail box (a
  square with `object-cover`), a shrinkable metadata column, and the remove
  action placed inside the row. This is a layout fix, not a behavior change.
- Delete of a Log is a real deletion of its records, summaries, and attachment
  content, and needs an explicit decision recorded in the implementing issue
  about confirmation wording and about whether deletion is recoverable.
- All copy reuses the existing product vocabulary: Log, Entry, Summary,
  Attachment, Field, Grouping, History Group, Log Settings, Room, Direct sync.
- History interaction changes are limited to the Logger application front end.
  The related recovery specification permits changes at the owning persistence
  and synchronization boundaries. No OpenAPI change or migration is planned.

## Testing Decisions

A good test asserts externally visible behavior through accessible roles and
names, and fails if a user cannot complete the outcome. Tests must cover both a
desktop viewport and a 390 px-wide mobile viewport, because two of the defects
in this work are viewport-specific.

Seams:

- One new browser test seam, on top of the existing Logger Playwright suite:
  one new spec file that drives the Log history, the record details dialog, the
  shared confirmation dialog, the Summary dialog, the "Create a Log" dialog
  states, the grouping control, and the Log card menu, all through role- and
  name-based queries, matching the idiom of the existing specs.
- One new mobile project for that spec (a 390x844 viewport with touch enabled),
  so the mobile attachment-row layout and the tile hit sizes are asserted in a
  real mobile browser. This is the smallest new seam that covers the mobile
  defect: no unit test can observe an off-screen button.
- No new unit-test seam is added for these changes: the work is view and
  interaction behavior, and the existing unit suites remain unchanged.

Prior art: the existing Logger Playwright specs in the application's test
directory, which create Logs from templates, add Entries and images through file
choosers, and assert on roles such as region, dialog, button, and heading; and
the offline spec, which proves behavior against the production preview build
with the service worker active.

Acceptance checks at a glance:

- Tapping any tile or card opens the record details dialog; the dialog shows all
  field values, full note text, and the full captions.
- Delete in the dialog shows a confirmation that names the record; declining
  leaves the record and closes cleanly.
- No tile or card carries an Edit, Delete, or note-toggle control outside the
  dialog.
- Summary create and edit use the dialog, close on save, and refresh the group
  behind them.
- "Create a Log" on a 390 px viewport shows every template without scrolling,
  and the blank form is one tap from the list.
- An imported Attachment in the Entry editor can be removed at 390 px width; the
  remove button's box stays inside its row.
- Grouping override shows a marker and a restore action, and does not persist
  across reload.
- Log cards show entry count and last-entry date, and expose Rename and Delete.

## Out of Scope

- Changes to storage or sync behavior beyond the related Logger recovery
  specification.
- Any OpenAPI or generated-client change.
- New record kinds, new field kinds, or new grouping options.
- Push notifications and closed-browser reminder delivery.
- Device pairing flows beyond the confirmation idiom and the disabled-action
  explanation noted above; their functionality stays as it is.
- Visual restyling of the design-system components themselves; the dialog,
  card, and button appearance stays as the shared packages define it.
- The sync-status duplication fix and the Field editor "Order" input metadata
  fix are noted as adjacent small defects; they belong to separate tickets, not
  to this spec, unless folded in by a future triage decision.
- A Log-entry counter or analytics of any kind.

## Further Notes

- Evidence for this spec comes from a manual UX review of the running
  application in desktop and 390 px mobile viewports, including the measured
  mobile overflow of the Attachment remove control, the measured scrolling size
  of the "Create a Log" dialog, and an observed dialog focus trap.
- The review was done in an isolated browser context with created test data,
  which was then discarded; no user data was touched.
- Malformed or unavailable network responses from the local stack were ignored
  during the review; they are unrelated to this interaction model.
- This spec breaks no public contract. The project is unreleased, so the old
  interaction patterns are deleted rather than preserved.
- Recommended split into implementation issues: (01) record details dialog and
  tile de-controls, (02) shared confirmation dialog and its four call sites,
  (03) Summary dialog and removal of the inline form, (04) "Create a Log"
  two-state dialog and fixed header, (05) grouping control relocation and
  override marker, (06) Log card actions and counts, (07) Attachment row layout
  fix, (08) browser tests with the desktop and mobile projects.
