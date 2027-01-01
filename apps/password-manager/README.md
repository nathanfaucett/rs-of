# Password-manager reference application

This Svelte application demonstrates the platform's north-star workflow. It is intentionally small and is **not a qualified production password manager**.

## Create and reopen a local vault

Use a disposable browser profile. Follow [Local development](#local-development) and open the Password Manager URL that Portless prints.

1. Select **Create master password** after you enter and confirm a test password. Select **Create new vault**, enter a name, and select **Create vault**.
2. Select **New item**, then **New secure note**. Give it a name and select **Create item**.
3. Reload the same URL and unlock with the master password. The note is still in the vault.

Use the production build to verify an offline reload. See [Local development](#local-development) for the Chromium check. To sync an existing local vault, follow [Sync through a server](#sync-through-a-server) and link it to your account. Stop the development processes with Ctrl+C.

## Current local behavior

- Vaults use the browser `@ofsdk/sql` package and IndexedDB.
- Core local vault operations do not require an account or a server.
- On first use, create a master password. Unlock Password Manager once. If you have only one vault, it opens immediately. If you have more, choose one. The list stays open while account vaults restore, when the account password is different, and when an invite waits. Create a vault with only a name. Use **Switch vault** to change vaults in the same session. Lock, inactivity expiry, reload, and sign-out end the web unlock session. After the vault opens, the page that you used opens again. If its item is not in that vault, the item list opens with a message.
- Search and filters work together. Copy the username or password of a login from the list. Select an item name to view its details, copy a value, move it to an existing folder or to Trash, or choose **Edit**. Details show the item values first and leave out empty fields. Details appear beside the list on desktop and replace it on narrow screens. Browser Back or **Close details** returns to the item in the list. The page address contains only the item ID. After you save an item, its details open and a message confirms the save. Search, filters, folder, and order stay until the vault locks or you switch vaults. Login details show password history. **Launch** opens a valid HTTP or HTTPS website in a new tab, and uses HTTPS when the saved website has no scheme.
- Use **Vault**, **Tools**, **Trash**, and **Settings** in the desktop sidebar or mobile bottom bar. **Tools → Password generator** makes a password without an unlocked vault and keeps nothing. Lock the vault from the sidebar or mobile header. On the web, sign in from Settings and link each local vault to your account to sync it through your server.
- **Settings** has three sections. **Sync and devices** (`/settings`) has devices, the Sync Server, and vault linking. **Security** (`/settings/security`) has the lock timeout, the master password, and **Lock vault**. **Sharing** (`/settings/sharing`) has your sharing ID when you are signed in. It also has the invites that you received, and the vault members or what to do first. The extension has no Sharing section.

- Press Enter to submit master-password setup, unlock, or vault creation. A new or changed master password needs at least 12 characters and a strong result from a local check, which also works offline. **Generate passphrase** gives six words that you must save. An older, weaker master password still unlocks.
- Vault names are not encrypted. A Sync Server that stores the vault can read them. Item names, folder names, passwords, and notes stay encrypted.
- Protected values start masked. Use **Show** to reveal one field. Changing a populated hidden custom field to another type asks before clearing its draft value. Saved secure notes also start masked in the editor. Copy feedback appears near the copy button for a short time and does not include the value. It says if the application will clear the clipboard. See [Copied secrets](#copied-secrets).
- A confirmed inactivity timeout save starts a new deadline for the unlocked vault. Unlock loads the saved setting from the encrypted vault. Opening the unlock page again, for example with the Password Manager link in the sidebar, ends the unlocked session.
- Leaving a dirty item draft asks for confirmation. Locking does not ask: it clears the decrypted view and discards unsaved edits. A save already written to local storage can still be present after unlock. The editor opens again with the stored item, not with the discarded draft.
- If an item save is unconfirmed, use **Save** again in the same editor to check the stored item. The editor keeps the draft until it confirms the save or you leave the editor.
- A vault that has items but no device sync and no account link shows **This vault is only on this device**. The notice links to export and device sync. It also links to the Sync Server or, when you are signed in, to vault linking. **Dismiss** hides it for that vault on this device. An export does not hide it.
- When you create or open a vault, the app asks the browser to keep its storage, so that low disk space does not delete the vault. Firefox can ask you to permit this. Vaults work without this permission, but the browser can then delete them.
- Browser storage is not a recovery copy. For file transfer, see [Bitwarden transfer](#bitwarden-transfer).
- **Settings → Sync and devices → Sync Server** holds the **Sync Server URL** for this browser, and the sign-in and sign-out actions. The app checks that the server answers before it saves the URL. It checks again when it restores your sign-in, and shows **Server unreachable** if the server does not answer. Select **Try again** in Settings to repeat the check. Without a saved or built-in server, the card shows **Not connected**. **Remove saved server** returns to the server of the build, if it has one.
- Items stay in Trash until you restore them or confirm permanent deletion. There is no automatic deletion. Permanent deletion does not change existing exports.

Use test secrets only. Do not infer production cryptographic, browser, or remote synchronization qualification from local CRUD tests.

## Copied secrets

Where the platform permits it, the app clears a copied password or other protected value after 60 seconds or on lock. It first checks that the clipboard still holds that value. It never asks for permission to do this, and it does not clear a username or other visible value.

| Platform         | Result                                                                                                                                                                        |
| ---------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Web, Chrome      | Cleared only if you already permit this site to read the clipboard, and while this page is open and in focus. If another window has focus, the app clears it when you return. |
| Linux            | Cleared, also while another window has focus. The page cannot read the clipboard: native code compares a digest.                                                              |
| Chrome extension | Not cleared. A check needs a new permission, and the popup closes too early.                                                                                                  |
| Android          | Not cleared. Android refuses a check while another app has focus.                                                                                                             |

The app cannot clear the clipboard after you close or reload it. Clipboard managers can keep their own copy. Linux was tested on X11 only. If a check does not work, the copy message says that the value is not cleared.

## Bitwarden transfer

In the web app and extension, open **Tools → Import items** or **Tools → Export vault**. Keep a password-protected JSON export as your recovery copy. See [Bitwarden transfer](docs/bitwarden-transfer.md) for formats, limits and recovery.

## Local User identity API

`openUserIdentity` creates or unlocks one password-protected RSA-OAEP identity per User subject. The API uses a separate local SQL database and refuses invalid identity records before decryption. `changeUserIdentityPassword` changes only the encrypted private-key envelope. Password Manager uses the unlocked identity to open protected vault keys. Accepting a shared vault does not create or unlock a separate identity.

## Sync through a server

Use a ready [local Installation](../../README.md#local-backend) and a test vault created in the first browser profile.

1. Open **Settings** and sign in to the Sync Server. The local vault stays unlinked.
2. Unlock the local vault if needed, open **Settings → Sync and devices**, and select **Link vault to account**. Wait for sync to complete. Linking keeps the vault ID and encrypted history. If it fails, the local vault stays available.
3. Open the same Password Manager URL in a clean browser profile and sign in to the same account. Wait for account vaults to become ready, then unlock with the same master password. Open the restored vault and check the test note.

Keep the first profile until you confirm the restore.

Create an **account vault** from the unlocked selector. The same master password opens local vaults, owned account vaults, and accepted shares. A clean profile can sign in from Settings and restore the account identity and owned history before unlock. A known profile can unlock cached vaults offline. If the restored account uses a different master password, change this profile’s master password to match or use a clean browser profile. This change accepts a weak master password only if it is the one that the account already has. **Settings → Security → Change master password** rewraps retained identity records and keeps vault keys and item history.

The SDK synchronizes encrypted history in the background. Unlinked local vaults do not attach to Storage. A linked or accepted shared vault stays attached while a direct Room also exchanges its history. Password Manager does not configure Devices, Selection, or Resource placement.

The desktop sidebar and the mobile header show one sync status in words, for example **Only on this device**, **Syncing**, **Synced**, **Not connected**, or **Needs attention**. It combines device sync and server sync for the open vault, and a problem in either one is always shown. Select it to open the sync settings, which show each one separately. The app configures one SDK-wide sync status callback and owns status display and notice policy. The vault selector has no manual connect, restore, merge, attach, or sync controls. Signing out stops exchange without deleting local vaults. If credential cleanup fails, retry sign-out without clearing browser data. Guarded first-upload, restore, merge, revision, and publication checks remain active; the application automates the workflow, not the safety checks.

An owned vault attaches by its creation key or the Resource ID discovered through the account catalog. A joined Node without a catalog can restore only by known creation keys. A shared vault attaches by the owner's Storage Resource ID, which the application records locally when the member joins. Device Selection remains part of native Device-to-Device replication, not Password Manager browser sync.

The **Browser vault sync acceptance** CI job starts a fresh production Unified Node through Management Create. Chromium creates and edits a vault while the Sync Server is down. After sign-in and explicit linking, the test checks automatic upload through authorized Storage SQL and checks server files for the test master password and item plaintext. It stops the Node, restarts it with the same root and addresses, and checks that a clean profile can sign in and unlock the vault without a manual restore. It also checks automatic edits, offline history merge, and signed-out local edits that do not change the remote vault until sign-in. This check covers only the local Chromium web workflow. It does not cover Direct browser sync, native replication, or other browsers.

For a joined Unified Node, select both the owned vault SQL Resource and its separate encrypted User identity SQL Resource for the accepting and receiving Devices. In Password Manager Settings, point the browser at the receiving Node and sign in to the existing Installation. The receiving Node serves local SQL history. If the authority becomes unreachable, the Node can use previously verified issuer keys, placement policy, and creation-key mappings for existing Replicas. The open browser session can use a previously issued, unexpired SQL sync token. The joined Node can retain this authorization across a clean shutdown. After an abrupt stop or failed checkpoint write, it needs fresh authority responses. This does not permit offline sign-in or token renewal. Native exchange still requires live policy. A saved Selection does not confirm a usable Replica.

On Linux, after the frontend setup below, run `pnpm --filter @ofsdk/password-manager test:native-vault`. The Ubuntu Chromium CI check uses the same command. The tests resume pending pairing after a reload in Management Join and approve the same Device as an administrator of the existing Installation. They select the receiving Device’s vault and identity Resources in Management Storage. They block browser HTTP and WebSocket traffic to the accepting Node’s Storage and verify that the original master password unlocks the selected vault through the joined Node. After a clean shutdown and cold restart with the authority down, a SQL probe in an empty Chromium profile pulls the retained Replica with an unexpired token. The existing Password Manager profile locks and unlocks its local vault and checks the disconnected edit without a new sign-in. The tests verify native convergence after reconnect, and that learned revocation blocks a later exchange of a write already staged on the joined Replica without erasing the delivered browser copy. These checks do not qualify other topologies or every revocation race.

### Run browser vault sync acceptance locally

Use a Unix host with the [development toolchain](../../CONTRIBUTING.md), `wasm-pack`, the `wasm32-unknown-unknown` Rust target, and Playwright Chromium with its OS dependencies. Run from the repository root:

```sh
pnpm install --frozen-lockfile --ignore-scripts
pnpm rebuild wasm-pack
pnpm frontend:prepare
pnpm exec playwright install chromium
pnpm --filter @ofsdk/password-manager test:sync
```

These tests use OpenSSL to create a temporary certificate and start their own loopback HTTPS listeners. They do not need Portless or system trust changes. If the default backend ports (18420–18424) are busy, set `OF_SYNC_PORT_BASE` to a free range. The tests build the Node and use temporary data, not development data.

## Shared vaults

A signed-in User copies their own sharing ID from **Settings → Sharing** and sends it to the vault owner. The sharing ID identifies their account on the server. It is not an email address. The owner enters it on the same page. If an invite fails, the input stays and the error is at the field. Password Manager cannot check that a sharing ID exists, so the owner must check it. New invites give read and write access to that vault only. Password Manager does not change existing grants. A member signs in, opens an account vault with their own master password, and uses **Settings → Sharing** or **Switch vault** to see each invite with the owner's sharing ID and the access level. A member without an account vault is told to create one first. The vault name appears after the vault opens. **Accept** asks the owner for access to that vault only. The member then waits until the owner opens the vault while signed in. Password Manager then gives the member access through the server. When the invite is ready, the member selects **Open vault**. Other invites do not change. Password Manager gets the shared vault from the server and opens it in the same unlock session. The member can switch between it and their owned vaults without a password prompt. **Lock vault** locks them all. The owner's password is never used.

A read-only member's write is denied by the server, and the application shows that denial instead of losing the edit. When a member changes their password, only their own account data changes, so the vault data, the owner's access, and the other members are untouched. **Revoke** asks the owner for confirmation. A revoked member's later exchange is denied, and their local copy stays usable offline, which matches the documented no-erasure policy.

## Vault format and development data

See the [vault data guide](docs/vault-data.md) for the local data format and the development reset.

## Device settings

1. On each device, open **Settings → Sync and devices**. Use the same Password Manager HTTPS origin.
2. On the first device, select **Add a device**. On the other device, scan the QR code or open the invite link.
3. Compare the device codes and select **Confirm device** on the first device.

Approved devices exchange encrypted vault history when both are online. See [device pairing and direct vault sync](docs/devices.md) for codes, signaling servers, Room binding and recovery.

## Local development

Use the toolchain versions in `rust-toolchain.toml`, `.nvmrc`, and the root contributor guide. From the repository root:

```bash
pnpm install --frozen-lockfile --ignore-scripts
pnpm rebuild wasm-pack
pnpm frontend:prepare
pnpm --filter @ofsdk/password-manager dev
```

`pnpm frontend:prepare` builds local SQL/filesystem WASM and generated workspace dependencies. No sibling `ofdb` checkout is used.

Local vault use needs no service configuration. Use the [default Node setup](../../README.md#local-backend) to enable sign-in. Sign-in uses the ready Installation from the Node at `PUBLIC_UNIFIED_ORIGIN`. Set an origin only, with an optional port and no path. Only `vite dev` has a default: `https://unified.localhost:1355`, or the matching Portless URL for the worktree name and proxy port. A build without this value has no server: **Settings** shows **Not connected** and makes no server request until the User saves a URL. A deployed example is `https://node.example.com:3444`. If setup is incomplete, the sign-in page links to `PUBLIC_NODE_SETUP_URL` if the build sets it (`vite dev` supplies the local management URL). The Node must publish the selected IdP and Storage bases and permit the Password Manager origin to read its status. The selected Installation must permit that origin to use IdP and Storage APIs and provide the existing sign-in and consent UI. Unified Create configures access for the Password Manager origin. After Join, the existing Installation must permit that origin.

For a new OAuth Client, sign in as a User allowed to register it. Select **Accept** to register Password Manager, then **Allow** to grant access. The Application URI defaults to the URL that Password Manager is deployed at, including its path. An explicit fixed-client deployment can set `PUBLIC_UNIFIED_ORIGIN`, `PUBLIC_OIDC_CLIENT_ID`, `PUBLIC_OIDC_APPLICATION_URI`, `PUBLIC_IDP_BASE_URL`, and `PUBLIC_STORAGE_URL` (or `PUBLIC_STORAGE_BASE_URL`). Test launchers set fixture Client values; do not use those values for an Installation created by Node setup.

Create new vault always starts as a local operation. When signed in, the same automatic synchronization process uploads it in the background.

Run `pnpm --filter @ofsdk/password-manager test:offline` after preparing workspace dependencies and installing Playwright Chromium. It serves the production build on loopback and checks signed-out notices, an offline visit and reload of every route, and offline vault reopen with a real service worker. No Sync Server is required.

The browser must allow IndexedDB, Web Crypto, and the relevant service-worker/cache APIs for offline delivery. SQL synchronization does not require Web Locks. Use HTTPS or a secure loopback development context.

## Supported platforms

| Platform            | Support                                                           |
| ------------------- | ----------------------------------------------------------------- |
| Web, Chrome         | Supported. See the sections above and [below](#chrome-extension). |
| Linux x86_64        | Supported. CI builds a Debian package and an AppImage.            |
| Android 7 or later  | Supported. CI builds one APK for ARM64 and x86_64.                |
| macOS, Windows, iOS | Not supported. No builds or tests.                                |

Get the current builds from the project's [GitHub Pages index](../../docs/pages.md). Pull requests keep test builds as workflow artifacts.

### Limitations

- The apps have no store release and no automatic updates. Linux packages are not signed.
- Without a repository signing key, each Android build has a different temporary key. Android then refuses an update. You must uninstall the app first, which deletes its local vaults. Do not keep your only copy of a secret in the app. See [signing](../../docs/pages.md#password-manager-apps).
- Each app uses its own storage. It does not import vaults from the browser. Use sync or [Bitwarden transfer](#bitwarden-transfer).
- Published builds use the published web app's Application URI. They sync only with web and app builds that use the same URI.
- Linux: tests used Ubuntu 26.04 only. Vault use and sync were tested with a debug build. The release packages passed a start check. ARM64 is not built.
- Android: 32-bit devices are not supported. Tests used an Android 14 x86_64 emulator only. Physical and ARM64 devices, sign-in, and sync are not tested.
- Android password filling covers only the last opened vault and cannot save logins. Filling native apps passed on the emulator. Filling Chrome websites is not tested.

## Linux app

Build the desktop app from the repository root after `pnpm frontend:prepare`:

```sh
pnpm --filter @ofsdk/password-manager desktop:build --bundles deb,appimage
```

See [Linux setup, installation and sign-in](docs/native-apps.md#linux-app).

## Android app

Install a published APK, or build a debug APK. See [Android build and password filling](docs/native-apps.md#android-app).

## iOS sources

iOS is not supported. See [the retained iOS sources](docs/native-apps.md#ios-sources).

## Chrome extension

Build the extension:

```bash
pnpm --filter @ofsdk/password-manager build:chrome-extension
```

In Chrome, open `chrome://extensions`, turn on **Developer mode**, select **Load unpacked**, and choose `apps/password-manager/build-extension`. Open the popup, create a master password, and create a vault.

See the [Chrome extension guide](docs/chrome-extension.md) for sync, automatic lock, browser fill, permissions and tests.

## Reference-app scope

The platform milestones need basic encrypted CRUD, lock/unlock, item transfer, OIDC sign-in, Resource synchronization, and offline restart. The reference app is not a qualified production password manager.

Do not add a second synchronization or identity model for this application. Use the public `@ofsdk/sql` browser facade and `@ofsdk/sdk`.

## Checks

```bash
pnpm --filter @ofsdk/password-manager test
pnpm --filter @ofsdk/password-manager check
pnpm --filter @ofsdk/password-manager test:offline
pnpm --filter @ofsdk/password-manager test:extension
pnpm --filter @ofsdk/password-manager test:share
```

Offline checks use a production build and a real service worker. They do not replace remote synchronization qualification. Record failures and qualification limits in CI results rather than claiming success from unit tests.

Before `test:share`, run `pnpm exec portless proxy start --port 1355`. `test:share` starts a fresh Unified Node and uses two distinct Users with different vault master passwords. In Chromium it tests a copied sharing ID, failed invitations, a confirmed revoke, a new full-access invitation, rejection of a duplicate invitation over an existing read-only grant, account vault switching and lock, and isolation from the owner's other vault. It also blocks Storage exchange while an edit reaches the locked member directly. The member then delivers that edit through the original Resource to a third, server-only profile. The test checks the reverse handoff and convergence after both Users edit offline. It does not qualify native, extension, or WAN sharing.
