Status: ready-for-agent
Work status: resolved

# Sick Tracker

## Problem Statement

A caregiver tracking a sick person needs one offline-first place to record fever readings, fever medicine, fluid intake, food intake, and, for a baby, diapers. The details that matter depend on whether the patient is a baby, child, or adult. Logger currently offers fixed Templates with no patient choice, so a caregiver must build the right Log by hand or accept Fields that do not apply.

## Solution

Add one Sick Tracker Template to Logger. When a caregiver selects it, the Create a Log workflow asks for the patient type: Baby, Child, or Adult. The field preview and new Log reflect that choice. The caregiver can then use the existing timestamped Entry, editing, and day-grouped history workflows without a network connection.

The Template records temperature and how it was taken, acetaminophen or ibuprofen and its dose, liquids, whether the patient ate, and notes. Baby Logs also record diapers and milk-oriented liquid types. Child Logs use child-appropriate temperature methods and liquid types. Adult Logs omit diapers and liquid type.

## User Stories

1. As a caregiver, I want to choose Sick Tracker from the existing Create a Log workflow, so that I do not have to configure a sick-care Log from scratch.
2. As a caregiver, I want to select Baby, Child, or Adult before creating the Log, so that its Fields match the patient.
3. As a caregiver, I want to preview the Fields for the selected patient, so that I can confirm the Template before creating it.
4. As a caregiver, I want to return to the Template list without creating a Log, so that a patient selection never commits unintended data.
5. As a caregiver, I want Templates without configuration to create immediately as they do now, so that the new patient choice does not slow down existing workflows.
6. As a caregiver of a sick baby, I want a Log named Sick Baby, so that I can distinguish it from Logs for other patients.
7. As a caregiver of a sick child, I want a Log named Sick Child, so that its purpose is clear in the Logs list.
8. As a caregiver of a sick adult, I want a Log named Sick Adult, so that its purpose is clear in the Logs list.
9. As a caregiver, I want to record a temperature in Fahrenheit or Celsius, so that I can use the unit shown by my thermometer without converting it.
10. As a caregiver, I want to record how a temperature was taken, so that later readings can be interpreted correctly.
11. As a caregiver of a baby, I want Rectal, Armpit, Forehead, and Ear temperature-method choices, so that the choices match common baby measurements.
12. As a caregiver of a child, I want Oral, Ear, Forehead, and Armpit temperature-method choices, so that the choices match common child measurements.
13. As a caregiver of an adult, I want Oral, Ear, and Forehead temperature-method choices, so that irrelevant choices do not clutter the Entry form.
14. As a caregiver, I want to record Acetaminophen (Tylenol), Ibuprofen (Advil, Motrin), or another medicine, so that each dose has a clear medicine identity.
15. As a caregiver, I want to leave Medicine blank when an Entry is not a dose, so that a temperature-only or care-check Entry does not imply that medicine was given.
16. As a caregiver, I want to record another medicine's details in Notes, so that the two named fever medicines do not prevent other records.
17. As a caregiver, I want to record a dose in milligrams or milliliters, so that I can keep the amount in the unit on the medicine label.
18. As a caregiver of a baby, I want to record a non-negative whole number of diapers, so that I can follow diaper output during the illness.
19. As a caregiver of a child or adult, I want no Diapers Field, so that the Entry form contains only relevant care information.
20. As a caregiver, I want to record liquids in milliliters or fluid ounces, so that I can keep the amount in the unit I measured.
21. As a caregiver of a baby, I want Breast milk, Formula, Water, and Other liquid-type choices, so that milk intake is distinguishable from other fluids.
22. As a caregiver of a child, I want Water, Milk, Juice, and Other liquid-type choices, so that common child fluids are easy to record.
23. As a caregiver of an adult, I want no Liquid type Field, so that I can record the amount without unnecessary detail.
24. As a caregiver, I want to record whether the patient ate food, so that I can follow food intake during the illness.
25. As a caregiver, I want optional Notes, so that I can record context that the structured Fields do not capture.
26. As a caregiver, I want most Fields to be optional, so that a dose-only Entry or a diaper-only Entry does not require unrelated information.
27. As a caregiver, I want each Entry to retain its occurrence time, so that medicine doses and care checks form a usable timeline.
28. As a caregiver, I want day-grouped history, so that I can review each day of the illness with the existing Logger workflow.
29. As a caregiver, I want to edit sick-care Entries, so that I can correct a temperature, dose, unit, or other recorded value.
30. As a caregiver, I want Entries to survive an offline reload, so that sick-care records remain available without a network connection.
31. As a caregiver, I want each new Log and its Fields to have independent stable identities, so that editing one Log does not change the Template or another patient's Log.
32. As a Logger user, I want existing Templates and existing Logs to remain unchanged, so that adding Sick Tracker does not alter my current records.

## Implementation Decisions

- Extend the built-in Template model with optional select-style configuration. Each configuration choice has a stable identifier, label, ordered options, and a default option.
- Template building accepts selected option identifiers. Missing or invalid selections resolve to declared defaults. Existing Templates require no configuration and retain their behavior.
- The Sick Tracker declares one patient choice with Baby, Child, and Adult options. Baby is the default so omitted configuration has deterministic behavior.
- The Template builder produces the Log name and patient-specific Fields. Shared builder logic defines common Fields; patient-specific logic changes only the name, included Fields, and choice options.
- The Create a Log dialog gains a configuration state only for Templates that declare configuration. It shows the patient control, updates the existing field preview, supports returning to the Template list, and resets its transient state when closed.
- Log creation passes the selected configuration through the existing state and Template-instantiation path. No patient-configuration record is persisted. The result is an ordinary Log with ordinary Fields.
- All Sick Tracker Fields are optional. Medicine and choice Fields use their existing blank state for no answer. Eaten uses the existing Yes/No Field labeled "Ate food?" and defaults to No; it does not have a separate unanswered state.
- Temperature uses a decimal number with selectable Fahrenheit and Celsius units. Dose uses a decimal number with selectable milligram and milliliter units. Liquids uses a decimal number with selectable milliliter and fluid-ounce units. Diapers uses a non-negative integer with a fixed diapers unit.
- Medicine choices are Acetaminophen (Tylenol), Ibuprofen (Advil, Motrin), and Other. Other medicine details go in Notes. The feature supplies no dosing instructions or other medical guidance.
- Baby includes Rectal, Armpit, Forehead, and Ear temperature methods; Diapers; and Breast milk, Formula, Water, and Other liquid types.
- Child includes Oral, Ear, Forehead, and Armpit temperature methods; Water, Milk, Juice, and Other liquid types; and no Diapers Field.
- Adult includes Oral, Ear, and Forehead temperature methods and omits Diapers and Liquid type.
- Every Template instantiation creates fresh Log, Field, unit, and option identities. Editing a created Log never mutates the built-in Template.
- New Logs use day-grouped history and have no enabled reminder by default. A user can change Fields and reminders through existing Log Settings.
- Reuse the existing Entry form, validation, persistence, editing, history, offline storage, and synchronization behavior. Add no database schema, public API, OpenAPI, or wire-protocol change. Existing persisted Logs need no migration.
- Update current Logger documentation with the Template and patient-selection behavior.

## Testing Decisions

Good tests observe external behavior: the visible configuration and preview, the created Log and Fields, accepted Entry values, and persisted history after reload. They do not assert private component state or builder implementation details.

Use one primary feature seam: the existing production-build offline Chromium workflow. It covers Create a Log, patient configuration, Log creation, Entry creation and editing, persistence, and history after an offline reload. This is the highest existing seam and exercises the real state and store rather than a second test-only creation path.

Focused domain tests support that seam through the public Template and validation functions. They cover every patient variant, default and invalid configuration fallback, valid Logs and Fields, fresh identities, and Template immutability. Existing built-in Template tests are the prior art. Existing offline mixed-Template browser tests are the prior art for Entry and history behavior; existing Create a Log browser tests cover dialog compatibility.

Acceptance checks:

- [x] Sick Tracker appears in Create a Log, and its Baby, Child, and Adult choices show the correct preview and create the correctly named Log.
- [x] Each variant contains exactly the agreed common and patient-specific Fields, options, units, and optional behavior.
- [x] A dose-only Entry and a care-check Entry can be saved without filling unrelated Fields.
- [x] Entered values remain editable and visible in day-grouped history after an offline production-build reload for each patient variant.
- [x] Existing Templates without configuration still create immediately, and existing Create a Log behavior remains usable at supported desktop and mobile viewports.
- [x] Domain tests cover every patient variant, configuration fallback, fresh identities, validation, and Template immutability.
- [x] Logger type checking, linting, unit tests, production-build offline Chromium tests, and affected history-interaction Chromium tests pass.
- [x] Current Logger documentation matches the implemented behavior.

## Out of Scope

- Separate Sick Baby, Sick Child, and Sick Adult entries in the Template list; these are patient choices within one Sick Tracker Template.
- Conditional Fields or hiding Fields based on another Entry value.
- Automatic daily totals for diapers, liquids, doses, or temperatures.
- Medication schedules, dose calculations, interaction checks, maximum-dose warnings, or other medical guidance.
- A separate Symptoms Field, photos, or additional patient-tracking concepts not listed here.
- Enabled default reminders or changes to notification behavior.
- New Entry or Field kinds, persistence formats, synchronization behavior, public APIs, or wire protocols.
- Changes to existing Templates or persisted Logs.

## Further Notes

Implementation is split into two approved vertical slices:

1. [Configure and create a Sick Baby Log](issues/01-configure-sick-baby-log.md) supplies the generic configuration path and the first complete patient variant.
2. [Add Sick Child and Sick Adult Logs](issues/02-add-sick-child-adult-logs.md) is blocked by ticket 01 and adds the other two variants through the same path.

Tickets 01 and 02 are implemented and resolved. Logger type checking passed with 0 errors and 0 warnings, lint checked 87 files, 92 unit tests passed, 32 production-build offline Chromium tests passed, and the affected history-interaction suite passed 5 tests with 1 expected desktop-project skip. Acceptance qualifies local offline Chromium behavior only; it does not add or qualify native, WAN, signed-in Storage, or non-Chromium behavior.
