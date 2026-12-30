# 43. Fill cards and identities in the extension

Status: ready-for-agent

Blocked by: [41](41-extension-dynamic-forms.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

An extension User fills checkout and address forms.

## Acceptance checks

- [ ] Fields match by standard `autocomplete` tokens and tested heuristics.
- [ ] The User selects the card or identity. The card code needs an explicit choice.
- [ ] Custom item fields fill by name.
- [ ] The page set from ticket 41 includes checkout and address pages in several country formats.

## Scope and non-goals

Card forms in cross-origin payment frames need ticket 42.

## Current evidence

The extension fills logins only.
