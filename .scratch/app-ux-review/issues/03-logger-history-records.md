Status: needs-triage
Work status: resolved — implemented and merged to main in 71f89fee

# 03 Logger history records: caption, late night, notes, delete, sync reset

## User outcome

A Logger record reads correctly at any hour, shows its notes only when it has
some, carries its notes as the image caption, and can be removed from its row or
tile. A bound Room can be reset from this browser.

## Implementation

- `domain/templates.ts` adds the `Late night` meal slot from 23:00; a time
  before the first slot keeps taking the last slot, so a snack after midnight
  also reads as `Late night`.
- `store/logger.ts` writes the Entry's notes as the caption of its images when
  the image has none; the history tile shows a stored caption and the notes.
- `ui/EntryValues.svelte` skips empty values, and a tile skips only the text its
  caption already shows.
- `logs/[id]/+page.svelte` renders a delete action per row and tile.
- `devices/sync-binding.ts` adds `clearLoggerSyncMode`;
  `auth/application.svelte.ts` exposes `resetSyncChain`, and the shared
  `DeviceSettings.svelte` card gains `resetChainButton`/`resetChainText`/
  `resetChainConfirm`. `startNewChain` now returns the new phrase so
  `keepPhrase` stores it.

## Acceptance checks

- `pnpm --filter @ofsdk/logger test` (unit, includes new cases).
- `pnpm --filter @ofsdk/logger test:history` and `test:devices`.
- `pnpm --filter @ofsdk/ui test`.

## Current evidence or qualification limits

- Deleting keeps the durable deletion intents for image content, as before.
- An image caption only fills once, so a stored caption never changes on edit.
