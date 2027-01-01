# 16: Split Settings into sections

Status: ready-for-agent

Work status: resolved

Blocked by: None

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

Settings has Sync and devices, Security, and Sharing. Each section has its own address.

## Acceptance checks

- [x] Each section opens directly, supports Back, and works offline.
- [x] Existing device invite links still work.
- [x] Security has the lock timeout and master password.
- [x] Lock vault is a normal action and is not red.
- [x] Sharing appears only where the current app supports it, or explains what to do first.
- [x] Import and export stay under Tools.

## Scope and evidence

Only place the device settings; do not change their workflow. The device-groups work owns them.

## Comments

- Addresses: `/settings` (Sync and devices), `/settings/security`, and `/settings/sharing`. Sync and devices keeps `/settings`, so the invite link format does not change.
- Sharing tells the User to open a vault, sign in, or link the vault first. For a received vault it says that only the owner can invite people. The extension has no Sharing link, because shared vaults are managed in the web app.
- `AccountVaultSettings` is now `LinkVault` (Sync and devices) and `ChangeMasterPassword` (Security).
- Evidence: `offline.spec.ts` covers the sections, Back, and the **Lock vault** color. `offline-routes.ts` opens and reloads each section offline. Device invite, extension (30 passed, 1 skipped), sync, and real-Node sharing tests passed before the final merge. Pages were checked at 390 px and 1280 px, in light and dark mode, and by keyboard.
- Known failure, not from this change: `devices.spec.ts` "one invitation needs one local approval and survives reopening" fails at "Device is blocked here". It failed 8 of 8 times on the integration branch without this change.
- Under heavy load, sync and offline tests exceeded their time limits. They passed when they ran again with less load.
- No browser test: the received-vault message and the "link this vault first" message on Sharing.
- Not run: `test:extension-sync`, `test:native-vault`, and the Firefox and WebKit suites.
