# 18. Support Firefox, Edge, and Safari

Status: ready-for-agent

Blocked by: [03](03-web-and-extension-cutover.md), [17](17-extension-fill-coverage.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Let a User install the extension in their normal browser from its store.

## Acceptance checks

- [ ] One source tree builds Chromium, Firefox, and Safari packages. Browser differences stay in the build adapter and one API wrapper.
- [ ] Unlock, lock on timeout, fill, save, generate, both sync paths, and update pass in current Chrome, Edge, and Firefox.
- [ ] Direct sync has a supported place to run in each browser when the popup is closed, or the limit is documented and shown in status.
- [ ] The Safari extension ships inside the macOS and iOS apps and uses the native store instead of a second vault.
- [ ] Session keys are in memory-only browser storage in each browser. Where a browser has none, the vault locks when the worker stops.
- [ ] Each permission has a reason in the README. No permission is present that the package does not use.
- [ ] CI runs the extension acceptance suite in Chromium and Firefox. Safari has a recorded manual or macOS runner check.

## Scope and non-goals

Safari work starts after tickets 05 and 13. Store submission belongs to ticket 26. Firefox for Android is a later review.

## Current evidence

The manifest is Chromium Manifest V3 and `isExtensionPageSender` checks only `chrome-extension://`.
