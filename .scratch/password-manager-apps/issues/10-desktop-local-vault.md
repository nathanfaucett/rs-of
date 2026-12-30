# 10. Keep a local vault in the desktop app

Status: ready-for-agent

Blocked by: [04](04-item-rows.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A Linux User installs a development build, sets a master password, adds a login, restarts, and unlocks the same vault.

## Acceptance checks

- [ ] The Tauri host follows the Management app layout and separate Cargo build. The bundle ID is `com.aicacia.passwordmanager`. It includes no server crates.
- [ ] A native store crate combines `vault-core` with the SQL facade on Redb. Tauri commands contain no vault logic.
- [ ] The UI uses a Tauri transport at the existing vault transport seam. The webview has no vault database.
- [ ] Lists return summaries. Only a direct request returns one decrypted item.
- [ ] A strict CSP blocks remote content. Capabilities expose only used commands.
- [ ] A second start focuses the first window. Two processes cannot open one store.
- [ ] Data survives restart and a forced stop during a save.
- [ ] CI runs the flow on Linux.

## Scope and non-goals

The first native slice. Non-goals: full item features, sync, and signing.

## Current evidence

No native Password Manager app exists. The Management host sets no CSP. Do not copy that value.
