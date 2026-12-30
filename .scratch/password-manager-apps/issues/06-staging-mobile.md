# 06. Sync native Replicas on Android and iOS

Status: ready-for-agent

Blocked by: [05](05-staging-macos-windows.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Two native SQL Replicas converge in an Android emulator and an iOS simulator.

## Acceptance checks

- [ ] The shared fallback works in app-private storage on both systems.
- [ ] The convergence, interruption, and leftover-file tests from ticket 05 pass on both.
- [ ] CI runs both checks, or a recorded runner does until CI has the capacity.

## Scope and non-goals

Uses a small test host. It does not need the app. Non-goal: mobile background work.

## Current evidence

Android reports a different target OS from Linux, so it also returns `Unsupported`.
