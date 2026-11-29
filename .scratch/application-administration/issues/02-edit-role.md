# 02: Edit Role metadata and Permissions together

Status: ready-for-agent
Work status: resolved

## User outcome

One Role dialog edits Role details and Permission assignments.

## Scope

Add a Management Role update route and repository operation. Replace the separate Role Permissions card with an Edit action on each Role.

## Non-goals

No atomic multi-request transaction across metadata and Permission assignment routes. The UI reports partial completion and preserves unsaved selections.

## Acceptance checks

- Role name and description updates persist.
- Permission selection saves additions and removals.
- The separate Role Permissions card is absent.
- Focused Management tests and application checks pass.

## Dependencies

Existing Role and Role-Permission APIs.

## Current evidence

Roles now support metadata update. The Edit Role dialog includes Permission selection; the separate card is removed.

## Comments

Management crate tests, Svelte checks, and the seeded Management browser scenario pass. The scenario covers stale reads, permission-only saves, metadata-only saves, and partial-save reopening. The fresh Create scenario also passed its Edit Role assertions before a later unrelated merge failure.
