# Package the existing Password Manager with Tauri

Status: ready-for-agent

Work status: resolved

Milestone: [Additional resource and client support](../../docs/goal.md#m4--additional-resource-and-client-support)

## Goal

Write Password Manager once. Run the [current SvelteKit app](../../apps/password-manager/README.md) in the browser and ship it with Tauri on Linux, macOS, Windows, Android, and iOS. On Android and iOS, let Users fill saved logins in other apps and websites.

## Design

Bundle the app's static assets so it starts offline. Use one Tauri project in the existing app. Keep screens, vault logic, encryption, SQL WASM, IndexedDB, and SDK sync in the shared app. Fix shared problems there. Use platform code only for packaging and required OS integration.

Each installation has its own local data. Keep the existing data formats, APIs, and sync protocols. No migration or automatic access to a browser profile.

## Acceptance on each platform

- Install a build and start it offline without a dev server. Set a master password, create a vault, and save a login.
- Close the process. Reopen offline, verify the vault is locked, unlock it, find the login, and edit it. Verify the edit after another restart.
- Check navigation, keyboard input, copy, and lock on the target device.
- Sign in to a test Sync Server. Link the vault and verify edits sync both ways with the web app.
- Record the OS, device or simulator, build steps, and results. Identify any blocked checks before claiming support.

## Mobile autofill

Keep the installed app as the only vault writer. Both providers use one small, read-only Rust interface for matching and retrieving saved logins when the WebView is closed. Reuse the existing vault code and formats. The provider must work offline without direct access to WebView IndexedDB. If it needs a local snapshot, encrypt it and invalidate stale entries before publishing changes. Do not build a second sync engine.

On each mobile platform, enable the provider and close the app. Test a saved login in another app and in a browser. Require unlock when locked and explicit selection before filling. Return only the selected login to a verified target. Test cancellation, an unrelated domain, an unverified app, and a failed unlock. None may release credentials. Verify that edits, deletions, and sync updates remove stale results. Disable the provider and verify that filling stops.

## Scope

No separate native clients, vault rewrite, desktop autofill, saving from other apps, passkeys, browser extension changes, or store releases.

## Work

1. [Shared Tauri project and desktop builds](issues/01-tauri-desktop.md)
2. [Android build](issues/02-android.md)
3. [iOS build](issues/03-ios.md)
4. [Android autofill and shared login access](issues/04-android-autofill.md)
5. [iOS AutoFill](issues/05-ios-autofill.md)

The mobile builds can proceed independently after the shared project runs. iOS reuses the Rust interface from ticket 04.

## Comments

Closed on 2026-12-30. Support is limited to Linux and Android for now. macOS, Windows and iOS are out of scope. GitHub Actions builds the Linux and Android apps. The [app README](../../apps/password-manager/README.md#supported-platforms) lists the limitations.
