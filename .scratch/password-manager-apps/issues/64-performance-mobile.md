# 64. Meet mobile and autofill budgets

Status: ready-for-agent

Blocked by: [27](27-android-fill-browsers.md), [33](33-ios-fill.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A mobile User with 5,000 items gets fast unlock and autofill suggestions.

## Acceptance checks

- [ ] Recorded runs on one mid-range Android phone and one iPhone measure cold start, unlock, search, and autofill.
- [ ] The iOS extension stays below 80 MB peak memory.
- [ ] Background sync and idle battery use are recorded.
- [ ] Each missed budget has a fix or an accepted spec change with evidence.

## Scope and non-goals

Reuses the fixture from ticket 63 when it is available.

## Current evidence

No native Password Manager app exists.
