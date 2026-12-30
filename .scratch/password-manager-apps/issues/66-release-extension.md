# 66. Release the extension

Status: ready-for-human

Blocked by: [42](42-extension-frames.md), [44](44-extension-firefox-edge.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User installs the extension from the Chrome, Edge, or Firefox store.

## Acceptance checks

- [ ] Each store package comes from a tagged CI build.
- [ ] Permission reasons and privacy forms match actual behavior.
- [ ] A store update keeps the vault, pairing, and settings.
- [ ] The extension IDs are stable and recorded for OAuth and the desktop link.

## Scope and non-goals

The maintainer owns the store accounts and submission.

## Current evidence

Pages supplies an unpacked Chromium package.
