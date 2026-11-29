# 01: Clarify Installation-wide policy

Status: ready-for-agent
Work status: resolved

## User outcome

The assigned Role view does not imply that Installation is an Application.

## Scope

Rename the scope label and column only. Preserve the nil policy namespace and Management ownership.

## Acceptance checks

- Installation-wide is identifiable in the assigned Role table.
- Existing Installation and Application assignments are unchanged.
- Browser expectations use the new label.

## Dependencies

None.

## Current evidence

`UserRoles.svelte` previously rendered `Installation` in an `Application` column. It now renders `Installation-wide` in a `Scope` column.

## Comments

The fresh Create browser scenario passed the new label assertion before a later unrelated merge failure.
