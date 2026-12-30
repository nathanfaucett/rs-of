# 41. Fill multi-step and dynamic forms

Status: ready-for-agent

Blocked by: [02](02-match-and-generate-in-rust.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

An extension User fills sign-in on sites that show fields in steps or build forms with script.

## Acceptance checks

- [ ] Multi-step sign-in, single-page apps, open shadow roots, and late forms fill.
- [ ] Save and update prompts work after script-based sign-in and password change.
- [ ] The User can select fields for a custom fill and block the extension on a site.
- [ ] A versioned set of at least 50 local pages based on common sites runs in CI. A failure names the page.
- [ ] Fill never submits and never starts without a User action.

## Scope and non-goals

Top-level pages only. Tickets 42 and 43 add frames and other item types.

## Current evidence

Detection handles top-level login forms, and save needs a same-origin POST form.
