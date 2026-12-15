# 01: Time-label field for meal logs

**What to build:** A User configuring a Log can add a **Time label** field. Each Entry shows the label of the time slot that covers its occurrence time, in the Log's time zone, beside the Date & Time control and beside the record time in history. The Meals Template starts with Breakfast, Snack (am), Lunch, Snack (pm), Dinner, and Snack (evening).

**Blocked by:** None.

**Status:** ready-for-agent

Work status: resolved

## Scope and non-goals

Add a `timeLabel` field kind with an ordered slot list (`label` + local start time `HH:MM`). The label is derived from the Entry occurrence instant and is never stored, so correcting the time renames the Entry. A time before the first slot start uses the last slot. Validation skips time-label fields (they store no value), and the field editor hides the Required control for them. Do not add a stored Entry value, a SQL change, a migration, a new Log-level setting, a Log deletion path, or changes to other Templates.

## Dependencies

None. The field config is JSON in the existing `fields.config` column, so no schema change is needed. Prior art: the Meals offline workflow and the "See How You Eat" reference app (`of/.tmp/see-how-you-eat-app/notes.md`, kept as temporary evidence).

## Acceptance checks

- [x] The field kind picker offers "Time label", and the editor shows a slot list with a label, a start time, a remove action, and an add action.
- [x] `validateFieldDefinition` rejects an empty slot list, a slot with no name, and a slot with an invalid start time.
- [x] `validateEntry` skips time-label fields, so only real fields (for example the required photo) can block a save.
- [x] The Entry form shows the derived label and updates it live as the Date & Time value changes.
- [x] History shows the label beside the record time, on image tiles and rows, after save and after reload.
- [x] Editing the Entry time moves the label; renaming a slot in Log Settings updates existing history.
- [x] The Meals Template starts with the six meal slots above and a new Meals Log shows the label.
- [x] An Entry with a time-label field saves with a photo and reloads with photo, time, label, caption, and notes.

## Current evidence and qualification limits

`apps/logger/src/lib/domain/fields.ts` adds the `timeLabel` kind, `TimeLabelSlot`, `TimeLabelFieldConfig`, slot validation, and `timeLabelFor`. `apps/logger/src/lib/domain/entry.ts` skips time-label fields in `validateEntry`. `apps/logger/src/lib/domain/templates.ts` gives the Meals Template the six slots. `apps/logger/src/lib/ui/FieldEditor.svelte` edits the slots, and `apps/logger/src/lib/ui/EntryForm.svelte` shows the derived label. `apps/logger/src/routes/(app)/logs/[id]/+page.svelte` shows the label beside the record time. `apps/logger/README.md` documents the field.

Browser validation ran against the local dev server at `https://see-how-you-eat-app.logger.localhost:1355` in Chromium: a new Meals Log showed "Dinner" at 19:36, "Lunch" at 12:30, "Breakfast" at 09:15 and 08:00, "Snack (pm)" at 17:59, "Snack (evening)" at 22:45 and at 03:00 (the wrap case), and "Midday meal" after a slot rename. A save without a photo failed only on the photo. An entry saved with a photo and survived a reload. An empty slot list blocked the save with "needs at least one time label". Vitest (62 tests), `svelte-check`, and Biome pass.

Browser validation found and fixed one defect: the Entry form wrote `defaultValueFor`'s `undefined` into the values map for derived fields, and the store then read `.kind` of it. `EntryForm.svelte` now keeps derived fields absent from the map.
