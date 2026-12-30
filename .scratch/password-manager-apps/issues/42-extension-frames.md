# 42. Fill frames and block clickjacking

Status: ready-for-agent

Blocked by: [41](41-extension-dynamic-forms.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

An extension User fills a framed sign-in safely.

## Acceptance checks

- [ ] A same-origin frame fills. A cross-origin frame fills only when its own origin matches the item and the User confirms it.
- [ ] Page styles cannot hide, cover, move, or resize the menu so that a click fills without intent.
- [ ] A page with HTTP does not get an HTTPS login without a warning and confirmation.
- [ ] Tests include nested frames, sandboxed frames, and clickjacking pages.

## Scope and non-goals

Owns the page security boundary.

## Current evidence

The content script does not run in frames.
