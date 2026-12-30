# 25. Measure and enforce the performance budgets

Status: ready-for-agent

Blocked by: [05](05-desktop-app-and-native-store.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Let a User with a large vault get an immediate response on ordinary hardware.

## Acceptance checks

- [ ] A synthetic fixture generator makes 5,000 items in 3 vaults with realistic field sizes, history, and tombstones. It contains no real data.
- [ ] The ticket records one reference device for each platform.
- [ ] A repeatable command measures each budget that applies to a completed client and stores the raw result as CI evidence.
- [ ] CI fails when a stable metric is more than 20% worse than the accepted result. Timing that CI cannot measure reliably has a recorded device run for each release.
- [ ] Lists render only visible rows. Search does not decrypt the whole vault for each keystroke.
- [ ] One local edit does not reload or decrypt all items.
- [ ] Idle desktop and extension processes do no polling. The report states idle memory and CPU use.
- [ ] Each missed budget has a fix or an accepted change to the spec with evidence.

## Scope and non-goals

Start with web and desktop after ticket 05. Add mobile and autofill results as those tickets complete. Fix the owning layer; do not add a cache that hides a slow path.

## Current evidence

`readItems` loads and decrypts full item records. SQL costs are measured in `db/design.md`; client costs are not measured.
