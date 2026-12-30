# 01. Run the existing app on desktop

Status: ready-for-agent

Blocked by: None

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

## Outcome

A User can install the existing Password Manager on Linux, macOS, and Windows and use it offline.

## Scope

Add one Tauri project under Password Manager. Bundle the static SvelteKit build. Document development and install commands. Update the app scope guidance to allow Tauri packaging. Keep web and extension builds working. Keep all features in the shared app. The [spec exclusions](../spec.md#scope) apply.

## Acceptance

Run and record the [shared checks](../spec.md#acceptance-on-each-platform) on Linux, macOS, and Windows. Run the existing web and extension build and browser checks.

## Current evidence

Partial. Keep this ticket open for sign-in and platform checks.

- Ubuntu 26.04.1 x86_64, Xvfb, WebKitGTK 2.52.6. Ran `pnpm install --ignore-scripts`, `pnpm exec turbo run build --filter='@ofsdk/password-manager^...'`, then `pnpm --filter @ofsdk/password-manager desktop:build --debug --bundles deb`. After an interrupted build, resumed packaging with `--config '{"build":{"beforeBuildCommand":""}}'` using the completed Tauri static build. Extracted the Debian package with `dpkg-deb -x` and launched its binary with isolated XDG storage and no development server. No system install or network isolation.
- Created a master password, vault and login. Restarted, verified the lock, unlocked, found the login, copied its username, pasted it into the name, saved and locked. The rebuilt package reopened locked and showed the edit after unlock. Keyboard input and Settings navigation worked. The initial build reported a false offline setup error. The Tauri build now skips browser service worker setup and the warning is gone.
- After the initial SDK rejection, added exact packaged callbacks and an explicit web Application URI. The SDK keeps its service URL checks. Both positive tests failed before the change. All 11 browser SDK tests passed after it. SDK build, lint and type checks passed.
- Retested the debug executable with embedded assets against a fresh local Unified Node and Management through Portless. Used an existing local Unified binary and isolated data. Setup returned ready. The packaged app saved the Node URL and opened Management. Management called its native host path because the WebView reports Tauri. Its event listener was denied and the login form did not open. No native permissions or server trust rules changed. Consent, callback completion, vault linking and bidirectional sync remain blocked.
- Chromium extension build passed. Across an interrupted run and its continuation, 29 checks passed and one timed out. That check passed on retry with the startup check. The optional native shortcut check was skipped. Web and extension suites preceded the SDK change.
- No macOS or Windows hosts were available. Release installers, system installation, and fully disconnected operation remain unverified.
- Rust formatting and Clippy with the custom protocol passed. App lint and type checks passed. Chromium web build and all 9 offline checks passed. The parallel Vitest run passed 283 tests and timed out on 11. All 11 passed on focused single-worker reruns.
