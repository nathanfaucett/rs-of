# 01: Configure and create a Sick Baby Log

**What to build:** A caregiver can choose Sick Tracker when creating a Log, select Baby, review the resulting fields, and create a Sick Baby Log. They can record partial or complete timestamped Entries for fever care, medicine, diapers, liquids, food, and notes, then read those Entries after an offline reload.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

Work status: open

## Scope

- Add a generic, optional Template-configuration step for select-style choices. Templates without configuration keep their current immediate-create behavior.
- Add the Sick Tracker Template with Baby as its first patient choice. Use Baby as the default and fallback when configuration is absent or invalid.
- Show the selected patient's fields before creation and name the new Log "Sick Baby".
- Create the Baby Fields with fresh stable identities and no live link back to the Template:
  - Temperature: optional decimal with selectable Fahrenheit and Celsius units.
  - Temp taken: optional single choice of Rectal, Armpit, Forehead, or Ear.
  - Medicine: optional single choice of Acetaminophen (Tylenol), Ibuprofen (Advil, Motrin), or Other. Blank means no medicine; Other details belong in Notes.
  - Dose: optional decimal with selectable milligram and milliliter units.
  - Diapers: optional non-negative integer with a fixed diapers unit.
  - Liquids: optional decimal with selectable milliliter and fluid-ounce units.
  - Liquid type: optional single choice of Breast milk, Formula, Water, or Other.
  - Eaten: a Yes/No Field labeled "Ate food?".
  - Notes: optional short text.
- Keep day-grouped history. Add no enabled reminder by default.
- Apply configuration only while building the new Log. Persist the ordinary Log and Fields, not a separate Template-configuration record.
- Update current Logger documentation for the new Template and creation flow.

## Non-goals

- Child and Adult patient choices; ticket 02 adds them.
- New Entry, Field, persistence, synchronization, or wire-format behavior.
- Conditional Fields, aggregate daily totals, medication schedules, dosing calculations, or medical guidance.
- Changes to existing Templates or existing Logs.

## Acceptance checks

- [ ] The Create a Log workflow offers Sick Tracker, shows the Baby configuration and matching field preview, and creates a Log named "Sick Baby". Existing Templates without configuration behave as before.
- [ ] The created Baby Log contains exactly the Fields, options, units, and optional behavior listed above.
- [ ] A dose-only Entry and a care-check Entry can be saved without filling unrelated Fields. Their values remain editable and visible in day-grouped history after an offline production-build reload.
- [ ] Domain tests cover default and invalid configuration fallback, valid independent Log instantiation, and Template immutability.
- [ ] Logger type checking, linting, domain tests, and the affected production-build offline Chromium tests pass.
- [ ] Current Logger documentation describes the implemented behavior without linking to tracker files.

## Dependencies

- Reuse the existing Template, Log creation, Entry form, validation, persistence, and offline history seams.
- Use the existing production-build offline Chromium workflow as the primary acceptance seam; focused domain tests support it.

## Current evidence or qualification limits

- This ticket is an approved design only. No implementation or validation exists yet.
- Acceptance qualifies the local offline Chromium workflow only. It does not add or qualify native, WAN, or signed-in Storage behavior.
