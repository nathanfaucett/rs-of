# 03. Run the same app on iOS

Status: wontfix

Work status: closed, not completed

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

## Outcome

A User can install the existing Password Manager on iOS and use it offline.

## Scope

Add the iOS target to the shared project. Document how to build and run with Xcode. Check safe areas, the software keyboard, and resume after backgrounding. Keep all features in the shared app. The [spec exclusions](../spec.md#scope) apply.

## Acceptance

Run and record the [shared checks](../spec.md#acceptance-on-each-platform) on iOS.

## Current evidence

Browser WebKit tests do not qualify an installed iOS app.

Use the [iOS build instructions](../../../apps/password-manager/README.md#ios-sources). The locked Tauri CLI generates the host from the shared mobile entry point. For ticket 05, keep extension sources and project inputs outside the generated directory and apply them during initialization. No provider, data migration, API change, or wire change in this ticket.

Linux x86_64, no simulator or device. The Linux Tauri 2.11.4 CLI rejected `ios:init` because it has no iOS subcommand. Shell syntax passed. Ran the icon step against the CLI template and verified all 18 filenames, pixel sizes, and repeat output. Workspace package builds passed. Workspace frontend preparation stopped because this filtered install lacked SvelteKit for Logger, Management, and Pages. Password Manager preparation and `TAURI_ENV_PLATFORM=ios pnpm --filter @ofsdk/password-manager build` passed separately. The static build contains index.html and no sw.js.

On macOS, record Xcode, OS, simulator or device, signing, and build results. Run all shared checks above, including offline creation, locked restarts, edit persistence, navigation, copy, lock, and two-way web sync. Rotate the device and check safe areas. Open the software keyboard and check that fields and Save remain reachable. Background and resume the app and check lock state and saved data. All these checks remain open.

## Comments

Closed on 2026-12-30. Support is limited to Linux and Android for now. iOS is out of scope. No iOS acceptance check was run. The sources stay in the repository.
