# 01: Configure and create a Sick Baby Log

**What to build:** A caregiver can choose Sick Tracker when creating a Log, select Baby, review the resulting fields, and create a Sick Baby Log. They can record partial or complete timestamped Entries for fever care, medicine, diapers, liquids, food, and notes, then read those Entries after an offline reload.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

Work status: resolved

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

- [x] The Create a Log workflow offers Sick Tracker, shows the Baby configuration and matching field preview, and creates a Log named "Sick Baby". Existing Templates without configuration behave as before.
- [x] The created Baby Log contains exactly the Fields, options, units, and optional behavior listed above.
- [x] A dose-only Entry and a care-check Entry can be saved without filling unrelated Fields. Their values remain editable and visible in day-grouped history after an offline production-build reload.
- [x] Domain tests cover default and invalid configuration fallback, valid independent Log instantiation, and Template immutability.
- [x] Logger type checking, linting, domain tests, and the affected production-build offline Chromium tests pass.
- [x] Current Logger documentation describes the implemented behavior without linking to tracker files.

## Dependencies

- Reuse the existing Template, Log creation, Entry form, validation, persistence, and offline history seams.
- Use the existing production-build offline Chromium workflow as the primary acceptance seam; focused domain tests support it.

## Current evidence or qualification limits

- Implemented generic select-style Template configuration, the Baby Sick Tracker variant, current Logger documentation, focused domain coverage, and offline Chromium coverage. Child and Adult remain ticket 02 work. No persistence, API, OpenAPI, or wire-protocol changes were made.
- Validation ran from `/home/nathan/code/rust/aicacia/worktrees/of/fawn-cobble/of` against `../of-sick-tracker-01`:
  - `pnpm --dir ../of-sick-tracker-01 packages:prepare` — passed; 16 package builds successful (Turbo cache).
  - `pnpm --dir ../of-sick-tracker-01/apps/logger check` — passed; 0 errors and 0 warnings.
  - `pnpm --dir ../of-sick-tracker-01/apps/logger lint` — passed; 87 files checked.
  - `pnpm --dir ../of-sick-tracker-01/apps/logger exec vitest run src/lib/domain/templates.test.ts` — passed; 1 file, 9 tests.
  - `pnpm --dir ../of-sick-tracker-01/apps/logger test` — passed; 10 files, 90 tests.
  - `pnpm --dir ../of-sick-tracker-01/apps/logger test:offline` — production build passed; 30 Chromium tests passed.
  - `pnpm --dir ../of-sick-tracker-01/apps/logger test:history` — production build passed; 5 Chromium tests passed and 1 skipped (the mobile-only no-scroll test on the desktop project).
- Acceptance qualifies the local offline Chromium workflow for Sick Baby only. It does not add or qualify Child, Adult, native, WAN, or signed-in Storage behavior.
