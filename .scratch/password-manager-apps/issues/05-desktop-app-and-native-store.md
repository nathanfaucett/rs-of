# 05. Ship a Tauri desktop app with a native vault store

Status: ready-for-agent

Blocked by: [02](02-vault-core-and-vault-format.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Let a User install a desktop app on Linux, macOS, or Windows and use local encrypted vaults with no account and no network.

## Acceptance checks

- [ ] `apps/password-manager/src-tauri` follows the `apps/management` layout, plugin choices, and separate Cargo build. Its bundle ID is `com.aicacia.passwordmanager`. It does not include server crates.
- [ ] A native store crate combines `vault-core` with `ofdb-sql` on Redb. Tauri commands, and later the mobile services, call this crate. Commands contain no vault logic.
- [ ] The UI uses a Tauri transport at the existing vault transport seam. The webview has no vault database.
- [ ] Setup, unlock, create vault, switch vault, item edit, folders, trash, search, import, export, and lock work. The same UI test flow runs against web and desktop.
- [ ] List and search calls return summaries. Only a direct request returns one decrypted item.
- [ ] Data survives restart, an app update that keeps the vault format, and a forced stop during a save.
- [ ] A strict CSP blocks remote content. Capabilities expose only the commands that the app uses.
- [ ] A second app start focuses the first window. Two processes cannot open the same store.
- [ ] CI builds and starts the app on the three operating systems and runs the local vault flow.

## Scope and non-goals

Desktop only. Non-goals: sync, biometrics, browser integration, signing, and an updater.

## Current evidence

`apps/management/src-tauri` sets `csp` to `null`. Do not copy that value.
