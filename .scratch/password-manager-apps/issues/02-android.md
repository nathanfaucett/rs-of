# 02. Run the same app on Android

Status: ready-for-agent

Shared project from [01](01-tauri-desktop.md) available at `9bed4497`.

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

## Outcome

A User can install the existing Password Manager on Android and use it offline.

## Scope

Add the Android target to the shared project. Document how to build and install an APK. Check Back navigation, the software keyboard, and resume after backgrounding. Keep all features in the shared app. The [spec exclusions](../spec.md#scope) apply.

## Acceptance

Run and record the [shared checks](../spec.md#acceptance-on-each-platform) on Android.

## Current evidence

Partial. Keep this ticket open for signed-in checks.

- Android 14 (API 34), PMTest x86_64 emulator, Google WebView 113.0.5672.136. Used JDK 21, SDK 36 and NDK 29.0.13599879. Ran `pnpm install --frozen-lockfile`, `pnpm frontend:prepare`, then the [Android build and install commands](../../../apps/password-manager/README.md#android-debug-apk). The build failed before adding the Android project. The debug APK then built and installed.
- Disabled mobile data and Wi-Fi before launch. Android reported no active default network. Started from bundled files without Vite. Used ADB and Playwright attached to the installed WebView. Created a master password, vault and login. Force-stopped and restarted twice. Both starts required unlock. Found and edited the login after the first restart and verified the edit after the second. Startup and unlock exceeded 15 seconds under host load.
- The software keyboard opened. Android text input worked. Back dismissed the keyboard and returned from Settings to the vault. Home hid the app. Resume restored the vault. Lock returned to the unlock screen.
- The WebView denied Copy Username, including with an Android tap. Added the Tauri clipboard plugin with local Android text write permission only. Reinstalled the rebuilt APK with `adb install -r`. It opened locked and retained the edit. Copied the username and verified it by pasting into Search.
- No trusted test Sync Server was configured for the emulator. The local browser harness uses temporary HTTPS certificates. Sign-in, linking and two-way web sync remain unverified. No physical phone, ARM64 or release build was tested.
- App type check, two protected field browser tests, focused Biome checks and Rust formatting passed. Full app lint reported a formatting error in ticket 04's vault fixture. The Android build generates an unformatted Tauri config. Biome now skips that generated file.
