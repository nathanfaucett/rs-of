# 17. Fill more forms in the extension

Status: ready-for-agent

Blocked by: [03](03-web-and-extension-cutover.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Let a User fill the sign-in, sign-up, card, and address forms that they meet on ordinary sites.

## Acceptance checks

- [ ] The extension fills multi-step sign-in, single-page apps, open shadow roots, and forms that appear after load.
- [ ] It fills same-origin frames. A cross-origin frame fills only when its own origin matches the item and the User confirms it.
- [ ] It fills cards and identities by standard `autocomplete` tokens and tested heuristics.
- [ ] The User can choose fields for a custom fill. Custom fields on an item can fill by name.
- [ ] Save and update prompts work after script-based sign-in and password change.
- [ ] The User can block the extension on a site.
- [ ] The extension menu cannot be hidden, resized, or covered by page styles so that a click fills without intent. Tests include clickjacking pages.
- [ ] A versioned set of at least 50 local pages based on common sites runs in CI. A failure names the page.
- [ ] No fill occurs on an insecure page that matches an HTTPS item without a warning and confirmation.

## Scope and non-goals

Owns `src/extension` and the worker fill protocol. Non-goals: automatic submit and automatic fill on page load.

## Current evidence

The content script now runs with `all_frames: false` and handles detected top-level login forms.
