# 07: Add choice fields and safe Log schema changes

**What to build:** A user can configure single-select and multi-select fields and evolve a Log without losing historical values. Fields and options can be archived, and incompatible type changes use a replacement field instead of reinterpreting old Entries.

**Blocked by:** 06 — Add number fields and unit options

**Status:** ready-for-agent

## Scope and non-goals

- Add single-select and multi-select fields with stable option identities and configurable labels and order.
- Add field and option archiving, historical-value display, and a replacement workflow for field type changes.
- Apply safe schema behavior to every currently supported field type, including numeric, choice, and image fields when present.
- Do not add permanent historical-value erasure, live Template updates, user-authored reusable Templates, or compatibility shims for development formats.

## Acceptance checks

- [x] A user can configure and record single-select and multi-select values through the dynamic Entry form.
- [x] Entry values reference stable option identities, so option label changes do not change historical meaning.
- [x] Archiving a field hides it from new Entry forms while old Entries still display its definition and values.
- [x] Archiving an option prevents new selection while preserving historical values that reference it.
- [x] A field's type cannot be changed in place after Entries reference it; the UI supports creating a replacement and archiving the old field.
- [x] Required-validation changes apply only to new and edited Entries and never block historical reads.
- [x] Archived definitions and choice values survive offline reload, synchronization, restore, and independent offline edits when those capabilities are present.
- [x] Public-UI tests cover every supported field lifecycle and historical display path; focused tests, check, lint, and build pass.

## Evidence and qualification limits

This ticket preserves historical meaning; it does not provide a trash or retention workflow for Entries. Permanent erasure of archived values and automatic File System garbage collection remain outside the Logger specification.

## Comments

- Work status: resolved on `logger`. Choice fields plus archive/replace semantics that preserve historical values are in `domain/fields.ts` and `store/schema.ts` (all history records intentionally carry no `resolveBy`; the engine requires >=2 co-written columns per change and Logger issues partial UPDATEs — empty resolveBy merges disjoint rows, same as PM `vaults`). Covered by `domain/fields.test.ts`.

- Current work status: resolved on `logger`.
- Production Chromium and real-Node Chromium cover choice creation and values, stable option identities across rename, option archive with historical display, field replacement and archive, required changes, offline reload/merge, and signed-in clean restore.
