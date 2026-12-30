# 03. Run the same app on iOS

Status: ready-for-agent

Blocked by: Shared project from [01](01-tauri-desktop.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

## Outcome

A User can install the existing Password Manager on iOS and use it offline.

## Scope

Add the iOS target to the shared project. Document how to build and run with Xcode. Check safe areas, the software keyboard, and resume after backgrounding. Keep all features in the shared app. The [spec exclusions](../spec.md#scope) apply.

## Acceptance

Run and record the [shared checks](../spec.md#acceptance-on-each-platform) on iOS.

## Current evidence

Browser WebKit tests do not qualify an installed iOS app.
