# 44. Support Firefox and Edge

Status: ready-for-agent

Blocked by: [04](04-item-rows.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A Firefox or Edge User installs a test package and uses the vault, fill, and sync.

## Acceptance checks

- [ ] One source tree builds each package. Browser differences stay in the build adapter and one API wrapper.
- [ ] Unlock, timeout, fill, save, generate, both sync paths, and update pass in current Chrome, Edge, and Firefox.
- [ ] Session keys use memory-only browser storage.
- [ ] Direct sync has a supported place to run when the popup is closed, or status shows the limit.
- [ ] Each permission has a use and a reason in the README.
- [ ] CI runs the acceptance suite in Chromium and Firefox.

## Scope and non-goals

Non-goals: store submission and Firefox for Android.

## Current evidence

The package is Chromium only, and message checks accept only Chromium extension URLs.
