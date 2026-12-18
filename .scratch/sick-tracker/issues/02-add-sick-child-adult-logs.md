# 02: Add Sick Child and Sick Adult Logs

**What to build:** A caregiver can select Child or Adult in the Sick Tracker configuration step, see the matching field preview, and create a Sick Child or Sick Adult Log. Each variant supports timestamped sick-care Entries and offline history without Baby-only or Child-only Fields where they do not belong.

**Blocked by:** 01 — Configure and create a Sick Baby Log.

**Status:** ready-for-agent

Work status: resolved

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

- [x] The Sick Tracker configuration step offers Baby, Child, and Adult, updates its field preview for each choice, and creates Logs with the corresponding names.
- [x] Child and Adult Logs contain exactly the common and patient-specific Fields listed above; Baby remains unchanged.
- [x] Each new variant can save a partial Entry and a complete care-check Entry, edit them, and show them in history after an offline production-build reload.
- [x] Domain tests instantiate and validate every patient variant with fresh stable identities and verify that configuration does not mutate the Template.
- [x] Logger type checking, linting, domain tests, and the affected production-build offline Chromium tests pass.
- [x] Current Logger documentation describes all implemented patient choices without linking to tracker files.

## Dependencies

- Ticket 01 supplies the configurable Template workflow, common Sick Tracker Fields, and test seam.
- Reuse the existing Entry form, validation, persistence, and offline history behavior.

## Current evidence or qualification limits

- Implemented Child and Adult through ticket 01's configuration path and shared Sick Tracker Fields. Baby behavior is unchanged. No persistence, API, OpenAPI, synchronization, or wire-protocol changes were made.
- Child and Adult domain and production-build offline Chromium tests failed before their implementations because the choices fell back to Baby; their focused checks passed after implementation.
- Validation ran from `/home/nathan/code/rust/aicacia/worktrees/of/fawn-cobble/of` against `../of-sick-tracker-02`:
  - `pnpm --dir ../of-sick-tracker-02 install --frozen-lockfile --ignore-scripts` — passed; 801 locked packages reused from the local store.
  - `pnpm --dir ../of-sick-tracker-02 packages:prepare` — passed; 16 package builds successful (Turbo cache).
  - `pnpm --dir ../of-sick-tracker-02/apps/logger exec vitest run src/lib/domain/templates.test.ts` — passed; 1 file, 11 tests.
  - `pnpm --dir ../of-sick-tracker-02/apps/logger check` — passed; 0 errors and 0 warnings.
  - `pnpm --dir ../of-sick-tracker-02/apps/logger lint` — passed; 87 files checked.
  - `pnpm --dir ../of-sick-tracker-02/apps/logger test` — passed; 10 files, 92 tests.
  - `pnpm --dir ../of-sick-tracker-02/apps/logger test:offline` — production build passed; 32 Chromium tests passed.
  - `pnpm --dir ../of-sick-tracker-02/apps/logger test:history` — production build passed; 5 Chromium tests passed and 1 skipped (the mobile-only no-scroll test on the desktop project).
- Acceptance qualifies the local offline Chromium workflow for Baby, Child, and Adult. The new variant workflows ran at the offline suite's desktop viewport; existing desktop and mobile Create a Log and history-interaction coverage passed. Native, WAN, signed-in Storage, and non-Chromium behavior were not run or qualified.
