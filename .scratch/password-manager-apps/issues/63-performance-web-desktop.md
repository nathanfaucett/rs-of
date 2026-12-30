# 63. Meet web and desktop speed budgets

Status: ready-for-agent

Blocked by: [11](11-desktop-item-work.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User with 5,000 items gets an immediate response on web and desktop.

## Acceptance checks

- [ ] A generator makes the synthetic fixture with realistic sizes, history, and deleted items.
- [ ] One command measures the spec budgets and stores raw results. The ticket records the reference devices.
- [ ] CI fails when a stable metric is more than 20% worse than the accepted result.
- [ ] Lists render visible rows only. Search does not decrypt all items for each keystroke. One edit does not reload all items.
- [ ] Idle clients do no polling. Results include idle memory and CPU.
- [ ] Each missed budget has a fix or an accepted spec change with evidence.

## Scope and non-goals

Fix the owning layer. Do not add a cache that hides a slow path.

## Current evidence

The client loads and decrypts full records. Client costs are not measured.
