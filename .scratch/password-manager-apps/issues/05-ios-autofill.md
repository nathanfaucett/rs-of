# 05. Fill saved logins on iOS

Status: wontfix

Work status: closed, not completed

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

See [setup](../../../apps/password-manager/README.md#ios-autofill). The extension reads only the existing encrypted snapshot through the shared query. No migration or wire change. Ticket 04 owns host registration and snapshot updates.

Linux x86_64. The release bridge test used the encrypted web fixture and passed listing, invalid selection, and selected fill. Release static library, Clippy, shell syntax, plist parsing, and isolated iOS path compilation passed. A sample Xcode project with xcodeproj 1.28.1 passed embedding, dependency, source, build phase order and entitlement checks. The iOS bridge build stopped in ring because xcrun is unavailable. Swift compilation, Tauri project generation, signing and all physical device checks remain open. Record iPhone model, iOS and Xcode versions, associated domain, Safari, extension restart and all mobile checks above.

## Comments

Closed on 2026-12-30. Support is limited to Linux and Android for now. iOS is out of scope. The Swift extension was never compiled. The sources stay in the repository.
