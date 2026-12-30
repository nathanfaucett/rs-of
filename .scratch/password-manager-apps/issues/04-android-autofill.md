# 04. Fill saved logins on Android

Status: ready-for-agent

Blocked by: [02](02-android.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

## Outcome

A User can select a saved login in another app or browser without opening Password Manager.

## Scope

Implement the shared Rust interface and test it with vault data from the Svelte app. Connect it to an [Autofill Service](https://developer.android.com/identity/autofill/autofill-services) and a [Credential Manager provider](https://developer.android.com/identity/sign-in/credential-provider) for password requests. Keep editing and sync in Svelte. The [spec exclusions](../spec.md#scope) apply.

## Acceptance

Run the [mobile autofill checks](../spec.md#mobile-autofill) on a physical device. Test both Android entry points. Check a native login form and a website in Chrome. Reject a website origin supplied by an untrusted app. Document setup, OS version, and results.

## Current evidence

The current web app does not provide Android system autofill. Browser tests cannot verify this integration.
