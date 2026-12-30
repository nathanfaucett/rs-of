# 04. Fill saved logins on Android

Status: ready-for-human

Work status: resolved

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

## Outcome

A User can select a saved login in another app or browser without opening Password Manager.

## Scope

Implement the shared Rust interface and test it with vault data from the Svelte app. Connect it to an [Autofill Service](https://developer.android.com/identity/autofill/autofill-services) and a [Credential Manager provider](https://developer.android.com/identity/sign-in/credential-provider) for password requests. Keep editing and sync in Svelte. The [spec exclusions](../spec.md#scope) apply.

## Acceptance

Run the [mobile autofill checks](../spec.md#mobile-autofill) on a physical device. Test both Android entry points. Check a native login form and a website in Chrome. Reject a website origin supplied by an untrusted app. Document setup, OS version, and results.

## Current evidence

See [setup](../../../apps/password-manager/README.md#android-password-filling).

- Rust provider tests use an encrypted snapshot from the Svelte code. They cover unlock, explicit selection, wrong password, unrelated origin and stale selection.
- Browser tests of the real vault session cover edit, deletion, master password change, account change, a failed snapshot write, unchanged sync and a remote change. The unchanged sync check failed against the old code. Sync validation runs on every exchange and had cleared the snapshot each time.
- Android 14 (API 34) x86_64 emulator, combined debug APK. The app was stopped before each fill. A separate native app tested both entry points. The Autofill Service got no offer at first because Android hid the target app from the provider. The manifest now declares launchable apps.
- Autofill Service: unlock, selection and fill passed. Cancel and a wrong password left the fields empty. An unrelated app showed no matching logins. An untrusted app with a WebView that claims `https://example.org` sent a fill request and got no offer.
- Credential Manager: unlock, selection and the returned credential passed. Cancel and a wrong password returned no credential.
- Created, edited and trashed a login in the installed app. After each change the closed app filled the new password, then no login. The snapshot stayed after a locked restart.
- After disabling both services, no offer appeared and Credential Manager returned no credential.
- The emulator has Chrome 113. It cannot use a third-party service natively. Website filling, sync updates on Android, an ARM64 build and a physical device remain unverified.

## Comments

Closed on 2026-12-30. Support is limited to Linux and Android for now. Filling in native apps is delivered. Chrome website filling, sync updates on Android and physical devices were not tested. The app README lists these limitations.
