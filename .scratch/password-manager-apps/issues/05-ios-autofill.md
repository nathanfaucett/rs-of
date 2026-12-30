# 05. Fill saved logins on iOS

Status: ready-for-agent

Blocked by: [03](03-ios.md) and the shared Rust interface from [04](04-android-autofill.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

## Outcome

A User can select a saved login in another app or browser without opening Password Manager.

## Scope

Add an [AutoFill Credential Provider extension](https://developer.apple.com/documentation/authenticationservices/ascredentialproviderviewcontroller). Configure the app and extension to share only the protected data needed by the Rust interface. Keep editing and sync in Svelte. The [spec exclusions](../spec.md#scope) apply.

## Acceptance

Run the [mobile autofill checks](../spec.md#mobile-autofill) on a physical device. Test a native app with an associated domain and a website in Safari. Test extension restart while the app is closed. Document setup, OS version, and results.

## Current evidence

The current web app does not provide iOS system autofill. Browser tests cannot verify this integration.
