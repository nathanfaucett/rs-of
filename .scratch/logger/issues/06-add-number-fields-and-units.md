# 06: Add number fields and unit options

**What to build:** A user can configure numeric fields with validation and fixed or selectable units, record exact amount-plus-unit values, and use Walks and Kid Counts Templates without Logger silently converting values.

**Blocked by:** 05 — Build blank Logs and edit basic fields

**Status:** ready-for-agent

## Scope and non-goals

- Add integer-only and decimal number fields with optional minimum, maximum, step, and default amount.
- Support no unit, one fixed unit, or several selectable units with stable identities, labels, optional symbols, and a default unit.
- Store the entered amount and selected unit identity as the Entry value.
- Add the Walks distance/duration and Kid Counts integer-count workflows and Templates.
- Do not add automatic conversion, derived arithmetic, charts, trends, choice fields, or field archiving.

## Acceptance checks

- [ ] Number fields enforce integer or decimal input and configured limits, steps, required state, and defaults through the dynamic Entry form.
- [x] A fixed unit such as kids is displayed and retained with the Entry value.
- [x] A user can record Walk distance in kilometers or miles and duration in minutes or hours through selectable unit options.
- [x] Changing a selected unit never recalculates the entered amount.
- [x] Numeric validation applies to the entered amount and does not infer cross-unit conversion.
- [ ] Amounts and unit identities survive Entry edit, offline reload, synchronization, and clean restore when those capabilities are present.
- [x] Walks supports its numeric and text workflow, and Kid Counts supports a required integer count with optional text; image fields compose with Walks when image support is present.
- [ ] Public-UI and domain validation tests cover invalid numbers, boundaries, fixed/selectable units, and no-conversion behavior; check, lint, and build pass.

## Evidence and qualification limits

Units are labels and stable value identities, not a conversion system. Final Template acceptance, including all optional Walks images and synchronization interactions, is completed in ticket 12.

## Comments

- Work status: resolved on `logger`. Number fields with fixed and selectable units are in `domain/fields.ts`; changing a unit leaves the amount unchanged and units survive create/edit/reload. Covered by `domain/fields.test.ts` (part of the 52/52 domain suite).

- Current work status: in progress.
- Walks and Kid Counts are covered in offline Chromium. Tests verify selectable units without conversion and a fixed kids unit with integer validation. Finish remaining dynamic-form boundaries and signed-in unit restore.
