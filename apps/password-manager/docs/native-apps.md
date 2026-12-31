# Native apps

## Linux app

Install the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/). Run the frontend setup through `pnpm frontend:prepare`. Then run from the repository root:

```sh
pnpm --filter @ofsdk/password-manager desktop
pnpm --filter @ofsdk/password-manager desktop:build --bundles deb,appimage
```

The first command starts Vite on loopback port 1420 and opens the development window. The second bundles the static app. Close the development window before you build. Find the packages under `apps/password-manager/src-tauri/target/release/bundle`.

- Debian or Ubuntu: run `sudo apt install ./password-manager-linux-amd64.deb`.
- AppImage: run `chmod +x password-manager-linux-amd64.AppImage`, then start the file.

Linux sign-in requires a Management web build that distinguishes its own native host from other Tauri apps.

For sign-in, set `PUBLIC_OIDC_APPLICATION_URI` at build time to the same Application URI as the web deployment. The packaged default is `https://password-manager.localhost:1355`. Keep the callback on the packaged origin.

## Android app

To install a published build, open the APK on the device and permit installation from that source.

To build a debug APK, run `pnpm frontend:prepare` at the repository root. Install JDK 21, Android SDK Platform 36, Build Tools 36, Platform Tools, and the NDK. Set `JAVA_HOME` and `ANDROID_HOME` to the JDK and SDK directories. Start an x86_64 emulator. Run from the repository root.

```sh
export NDK_HOME="$ANDROID_HOME/ndk/29.0.13599879"
rustup target add x86_64-linux-android
cd apps/password-manager
pnpm exec tauri android build --debug --apk --target x86_64
"$ANDROID_HOME/platform-tools/adb" install -r src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk
```

For an ARM64 phone, use `aarch64-linux-android` and `--target aarch64`. Open **Password Manager** from the launcher. The APK includes the static app and uses private WebView storage. It does not need a development server. Use test data only. Copy writes to the Android clipboard. The app does not clear it automatically.

### Android password filling

Use Android 9 or later for Autofill and Android 14 or later for Credential Manager. In Android Settings, search for **Autofill** or **Passwords, passkeys & accounts** and enable Password Manager as the preferred service. Disable it there to stop filling.

Open the vault to use for filling. Save a login with a username, password, and HTTPS website. Matching uses the exact origin in signed Google Chrome. Use Chrome 135 or later. In Chrome, open **Settings → Autofill Services** and select **Autofill using another service**. For a native app, add a website of the form `androidapp://com.example.app/<sha256>`. Replace the package and use the lowercase SHA-256 signing certificate digest without separators. Use a trusted app publisher's certificate. Package name alone does not qualify.

Close Password Manager. Choose **Unlock Password Manager** in a login form or password request. Check the target, enter your master password, and select a username. Cancel to return without filling. The provider cannot save logins. An encrypted copy covers only the last opened vault. Reopen that vault after account changes or changes received while locked.

## iOS sources

iOS is not supported. The sources are kept for later work. Nobody has compiled or run them on macOS.

Use macOS with Xcode, the iOS SDK, an iOS simulator runtime, XcodeGen, CocoaPods, and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/). Open Xcode once to finish setup. Install the workspace dependencies with the frozen lockfile and run `pnpm frontend:prepare` at the repository root.

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios
pnpm --filter @ofsdk/password-manager ios:init
pnpm --filter @ofsdk/password-manager ios:build
```

Install the Ruby gem with `gem install xcodeproj` before initialization. Run `ios:init` once per checkout. It generates the Xcode project under `src-tauri/gen/apple` and applies the app icon. It also embeds the AutoFill extension. Keep changes outside this generated directory. To regenerate, close Xcode, move the directory aside, and run `ios:init` again.

`ios:build` builds the static frontend and opens Xcode. Keep the command running. Select the iOS app scheme and a simulator or connected iPhone. For a device, select your team under Signing & Capabilities and enable Developer Mode on the phone. Use Edit Scheme to set Run to Release. Select Product → Run. Stop the app, disconnect the network, and launch it from the Home Screen. No Vite server is required.

The app uses installation-local WebView storage. Installed iOS behavior and sync are unverified.

### iOS AutoFill

Use the same Apple Developer team for the app and AutoFill targets. Register `group.com.aicacia.passwordmanager` for both App IDs. Check that both provisioning profiles permit App Groups and AutoFill Credential Provider. The group holds the encrypted login snapshot. The extension has no sync or editing controls.

Enable Password Manager in iOS AutoFill settings. Open a login page in Safari or an app with a matching associated domain. Choose Password Manager, check the displayed HTTPS origin, enter the master password, and select a username. The extension requires one service identifier from iOS and rejects ambiguous requests. Device behavior is unverified.
