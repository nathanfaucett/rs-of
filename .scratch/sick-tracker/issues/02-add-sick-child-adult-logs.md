# 02: Add Sick Child and Sick Adult Logs

**What to build:** A caregiver can select Child or Adult in the Sick Tracker configuration step, see the matching field preview, and create a Sick Child or Sick Adult Log. Each variant supports timestamped sick-care Entries and offline history without Baby-only or Child-only Fields where they do not belong.

**Blocked by:** 01 — Configure and create a Sick Baby Log.

**Status:** ready-for-agent

Work status: open

## Scope

- Add Child and Adult to the existing Sick Tracker patient choice. Keep Baby as the default and preserve the Baby behavior from ticket 01.
- Name new Logs "Sick Child" or "Sick Adult" according to the selected patient.
- Keep these common optional Fields in both variants: Temperature with selectable Fahrenheit and Celsius units, Medicine with the existing choices, Dose with selectable milligram and milliliter units, Liquids with selectable milliliter and fluid-ounce units, Eaten, and Notes.
- For Child, include:
  - Temp taken choices of Oral, Ear, Forehead, and Armpit.
  - Liquid type choices of Water, Milk, Juice, and Other.
  - No Diapers Field.
- For Adult, include:
  - Temp taken choices of Oral, Ear, and Forehead.
  - No Diapers or Liquid type Field.
- Keep day-grouped history and no enabled reminder by default.
- Update current Logger documentation for all three patient choices.

## Non-goals

- A separate Symptoms Field or other new Adult tracking concepts.
- Conditional Fields, aggregate daily totals, medication schedules, dosing calculations, or medical guidance.
- Changes to existing Logs, persistence, synchronization, or wire formats.
- Reopening the generic Template-configuration design except where the two new choices require it.

## Acceptance checks

- [ ] The Sick Tracker configuration step offers Baby, Child, and Adult, updates its field preview for each choice, and creates Logs with the corresponding names.
- [ ] Child and Adult Logs contain exactly the common and patient-specific Fields listed above; Baby remains unchanged.
- [ ] Each new variant can save a partial Entry and a complete care-check Entry, edit them, and show them in history after an offline production-build reload.
- [ ] Domain tests instantiate and validate every patient variant with fresh stable identities and verify that configuration does not mutate the Template.
- [ ] Logger type checking, linting, domain tests, and the affected production-build offline Chromium tests pass.
- [ ] Current Logger documentation describes all implemented patient choices without linking to tracker files.

## Dependencies

- Ticket 01 supplies the configurable Template workflow, common Sick Tracker Fields, and test seam.
- Reuse the existing Entry form, validation, persistence, and offline history behavior.

## Current evidence or qualification limits

- This ticket is an approved design only. No implementation or validation exists yet.
- Acceptance qualifies the local offline Chromium workflow only. It does not add or qualify native, WAN, or signed-in Storage behavior.
