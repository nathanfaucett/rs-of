# 01. Run the existing app on desktop

Status: ready-for-human

Work status: resolved

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

## Outcome

A User can install the existing Password Manager on Linux, macOS, and Windows and use it offline.

## Scope

Add one Tauri project under Password Manager. Bundle the static SvelteKit build. Document development and install commands. Update the app scope guidance to allow Tauri packaging. Keep web and extension builds working. Keep all features in the shared app. The [spec exclusions](../spec.md#scope) apply.

## Acceptance

Run and record the [shared checks](../spec.md#acceptance-on-each-platform) on Linux, macOS, and Windows. Run the existing web and extension build and browser checks.

## Current evidence

Linux passed the shared checks with a debug executable.

- Ubuntu 26.04.1 x86_64, Xvfb, WebKitGTK 2.52.6. Ran `pnpm install --ignore-scripts`, `pnpm exec turbo run build --filter='@ofsdk/password-manager^...'`, then `pnpm --filter @ofsdk/password-manager desktop:build --debug --bundles deb`. After an interrupted build, resumed packaging with `--config '{"build":{"beforeBuildCommand":""}}'` using the completed Tauri static build. Extracted the Debian package with `dpkg-deb -x` and launched its binary with isolated XDG storage and no development server. No system install or network isolation.
- Created a master password, vault and login. Restarted, verified the lock, unlocked, found the login, copied its username, pasted it into the name, saved and locked. The rebuilt package reopened locked and showed the edit after unlock. Keyboard input and Settings navigation worked. The initial build reported a false offline setup error. The Tauri build now skips browser service worker setup and the warning is gone.
- After the initial SDK rejection, added exact packaged callbacks and an explicit web Application URI. The SDK keeps its service URL checks. Both positive tests failed before the change. All 11 browser SDK tests passed after it. SDK build, lint and type checks passed.
- The packaged Linux app initially opened Management without a login form. Management assumed any Tauri WebView was its own native host. Its web build now uses web login in other apps. No IPC permissions or server trust rules changed. The new native capability test failed before the fix. All 69 Management tests, lint and type checks passed after it.
- Retested with the embedded debug executable and a fresh Unified Installation through Portless. Selected the ready Node in Settings, registered the client, signed in, approved consent, returned to the packaged app, unlocked the existing vault and selected Link vault to account. The first server binary came from a checkout with SQL protocol 10. This branch uses protocol 9. Both identity and vault sync reported errors.
- Retested with a Unified Node built from this branch. Sign-in, consent, callback and vault linking passed. A desktop login reached the web app. A web edit reached the desktop app after a restart. Started the app in a network namespace with no network, unlocked, and edited the login. After reconnection the web app showed that edit.
- The first link attempt did not finish at a host load above 50. The app reported an IndexedDB open timeout. The same profile linked at normal load.
- The unoptimized debug Node overflowed its default stack during Installation setup. It ran with a 64 MiB stack limit. No optimized Node was tested here.
- Chromium extension build passed. Across an interrupted run and its continuation, 29 checks passed and one timed out. That check passed on retry with the startup check. The optional native shortcut check was skipped. Web and extension suites preceded the SDK change.
- No macOS or Windows hosts were available. Release installers and system installation remain unverified.
- Rust formatting and Clippy with the custom protocol passed. App lint and type checks passed. Chromium web build and all 9 offline checks passed. The parallel Vitest run passed 283 tests and timed out on 11. All 11 passed on focused single-worker reruns.

## Comments

Closed on 2026-12-30. Support is limited to Linux and Android for now. The Linux app is delivered. macOS and Windows acceptance was not run and is out of scope.

Built the release Debian package and AppImage on Ubuntu 26.04 x86_64 with the CI build command. Both started and showed master password setup under Xvfb. The Debian package was extracted, not installed. Vault use and sync ran only with the debug executable.
