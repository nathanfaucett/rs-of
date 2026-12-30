# Ship the Password Manager on iOS

Status: ready-for-human

Work status: open

Milestone: [Additional resource and client support](../../docs/goal.md#m4--additional-resource-and-client-support)

## Goal

Ship the existing Tauri app on iOS. Let Users fill saved logins in other apps and websites. iOS is not supported now.

## Design and acceptance

The [Linux and Android spec](../password-manager-apps/spec.md) owns the [design](../password-manager-apps/spec.md#design), [platform checks](../password-manager-apps/spec.md#acceptance-on-each-platform) and [autofill checks](../password-manager-apps/spec.md#mobile-autofill). They apply to iOS.

## Scope

The [shared exclusions](../password-manager-apps/spec.md#scope) apply.

The iOS sources are in the repository. Nobody has compiled or run them on macOS.

## Work

1. [iOS build](issues/01-ios-app.md)
2. [iOS AutoFill](issues/02-ios-autofill.md)
