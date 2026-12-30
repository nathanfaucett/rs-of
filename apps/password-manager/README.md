# Password-manager reference application

This Svelte application demonstrates the platform's north-star workflow. It is intentionally small and is **not a qualified production password manager**.

## Current local behavior

- Vaults use the browser `@ofsdk/sql` package and IndexedDB.
- Core local vault operations do not require an IdP account or Storage service.
- On first use, create a master password. Unlock Password Manager once, then choose any available vault. Create a vault with only a name. Use **Switch vault** to change vaults in the same session. Lock, inactivity expiry, reload, and sign-out end the web unlock session.
- Search and filters work together. Select an item name to view its details, move it to an existing folder, or choose **Edit**. Details appear beside the list on desktop and below it on narrow screens. Login details show password history. **Launch** opens a valid HTTP or HTTPS website in a new tab.
- Use **Vault**, **Generate**, **Trash**, and **Settings** in the desktop sidebar or mobile bottom bar. **Generate** makes a password without an unlocked vault and keeps nothing. Lock the vault from the sidebar or mobile header. On the web, sign in from Settings and link local vaults explicitly to sync through Storage.

- Press Enter to submit master-password setup, unlock, or vault creation. Setup shows the password rule and includes the password generator.
- Vault names are not encrypted. A Sync Server that stores the vault can read them. Item names, folder names, passwords, and notes stay encrypted.
- Protected values start masked. Use **Show** to reveal one field. Changing a populated hidden custom field to another type asks before clearing its draft value. Saved secure notes also start masked in the editor. Copy feedback does not include the value. The application does not clear the clipboard automatically.
- A confirmed inactivity timeout save starts a new deadline for the unlocked vault. Unlock loads the saved setting from the encrypted vault. Returning to the vault selector with the browser Back button ends the unlocked session.
- Leaving a dirty item draft asks for confirmation. Locking does not ask: it clears the decrypted view and discards unsaved edits. A save already written to local storage can still be present after unlock.
- If an item save is unconfirmed, use **Save** again in the same editor to check the stored item. The editor keeps the draft until it confirms the save or you leave the editor.
- Browser storage is not a recovery copy. For file transfer, see [Bitwarden transfer](#bitwarden-transfer).
- **Settings → Sync Server** holds the **Node URL** for this browser, the sign-in and sign-out actions, and the device settings. The Node URL is checked against the Node health endpoints before it is saved, and the same check runs when the app restores its sign-in on load and reports a notification when the Node does not answer.
- Items stay in Trash until you restore them or confirm permanent deletion. There is no automatic deletion. Permanent deletion does not change existing exports.

Use test secrets only. Do not infer production cryptographic, browser, or remote synchronization qualification from local CRUD tests.

## Bitwarden transfer

In the web app and extension, open **Tools → Import items** or **Tools → Export vault**. The current unlocked vault is the destination for import and the source for export.

- **Import:** Select Bitwarden JSON, password-protected JSON, or personal CSV. Choose a file or paste the data (16 MiB maximum). For an encrypted file, enter its export password. An optional existing folder receives only unfiled items. The app validates all input before it writes. Import adds copies with new IDs in one local batch; it does not merge or replace records.
- **Export:** Select a format and confirm the vault master password. For password-protected JSON, set and confirm a separate export password. All exports omit Trash, attachments, vault settings, and sharing. Restore items from Trash before export if you want to transfer them.
- **Recover:** Create a new vault and import your password-protected JSON file with its export password.

Both JSON variants preserve cards, identities, SSH keys, folders, favorites, notes, text/hidden/boolean custom fields, login URIs and match settings, TOTP values, passkeys on login items, password history, and creation and revision timestamps. The app stores passkeys in the encrypted vault and preserves them in JSON exports. It does not use them to sign in to sites. CSV export rejects login items with passkeys; use password-protected JSON to transfer them. The app preserves all password history; Bitwarden imports only the first five entries per item. Password-protected JSON export uses PBKDF2-SHA256. Import accepts bounded PBKDF2-SHA256 and Argon2id settings (up to 256 MiB). Account-restricted files require the original Bitwarden account. Import rejects organization or collection data, unsupported item types, linked fields, attachment records, HTTP authentication settings, password reprompts, archived or deleted items, and unknown fields.

CSV covers personal logins and secure notes. It does not carry IDs or timestamps. Export refuses data that CSV cannot preserve, such as password history, typed custom fields, URI match rules, empty folders, and duplicate folder names. It also refuses cells that a spreadsheet may treat as formulas. Use JSON when CSV export stops.

Transfer runs locally. Anyone with an unencrypted export can read its secrets. Keep it out of shared or synced folders and remove it after transfer. See the [released-client test harness](docs/bitwarden-cli-harness.md) and [Password Manager scope](bitwarden-scope.md). A local fixture does not qualify a round trip with a released client. To run the offline file-transfer check in Firefox or WebKit, set `OF_OFFLINE_BROWSER=firefox` or `OF_OFFLINE_BROWSER=webkit` and run `pnpm test:offline --grep 'transfers Bitwarden JSON'` from this app.

## Local User identity API

`openUserIdentity` creates or unlocks one password-protected RSA-OAEP identity per User subject. The API uses a separate local SQL database and refuses invalid identity records before decryption. `changeUserIdentityPassword` changes only the encrypted private-key envelope. Password Manager uses the unlocked identity to open protected vault keys. Accepting a shared vault does not create or unlock a separate identity.

## Signed-in Storage synchronization

On the web, sign-in does not unlock or upload a local vault. To sync one, unlock it, open **Settings**, and select **Link vault to account**. Linking protects the same vault key for the account identity. It keeps the vault ID and encrypted item history. An unsuccessful link leaves the local vault available.

Create an **account vault** from the unlocked selector. The same master password opens local vaults, owned account vaults, and accepted shares. A clean profile can sign in from Settings and restore the account identity and owned history before unlock. A known profile can unlock cached vaults offline. If the restored account uses a different master password, change this profile’s master password to match or use a clean browser profile. **Settings → Change master password** rewraps retained identity records and keeps vault keys and item history.

The SDK synchronizes encrypted history in the background. Unlinked local vaults do not attach to Storage. A linked or accepted shared vault stays attached while a direct Room also exchanges its history. Password Manager does not configure Devices, Selection, or Resource placement.

The desktop sidebar and Settings show live sync status. The app configures one SDK-wide sync status callback and owns status display and notice policy. The vault selector has no manual connect, restore, merge, attach, or sync controls. Signing out stops exchange without deleting local vaults. If credential cleanup fails, retry sign-out without clearing browser data. Guarded first-upload, restore, merge, revision, and publication checks remain active; the application automates the workflow, not the safety checks.

An owned vault attaches by its creation key or the Resource ID discovered through the account catalog. A joined Node without a catalog can restore only by known creation keys. A shared vault attaches by the owner's Storage Resource ID, which the application records locally when the member joins. The SDK does not probe retired creation keys or migrate Resources. Development-era shared vault bindings that used an unscoped identity are not migrated. Device Selection remains part of native Device-to-Device replication, not Password Manager browser sync.

The **Browser vault sync acceptance** CI job starts a fresh production Unified Node through Management Create. Chromium creates and edits a vault while the Sync Server is down. After sign-in and explicit linking, the test checks automatic upload through authorized Storage SQL and checks server files for the test master password and item plaintext. It stops the Node, restarts it with the same root and addresses, and checks that a clean profile can sign in and unlock the vault without a manual restore. It also checks automatic edits, offline history merge, and signed-out local edits that do not change the remote vault until sign-in. This check covers only the local Chromium web workflow. It does not cover Direct browser sync, native replication, or other browsers.

For a joined Unified Node, select both the owned vault SQL Resource and its separate encrypted User identity SQL Resource for the accepting and receiving Devices. In Password Manager Settings, point the browser at the receiving Node and sign in to the existing Installation. The receiving Node serves local SQL history. If the authority becomes unreachable, the Node can use previously verified issuer keys, placement policy, and creation-key mappings for existing Replicas. The open browser session can use a previously issued, unexpired SQL sync token. The joined Node can retain this authorization across a clean shutdown. After an abrupt stop or failed checkpoint write, it needs fresh authority responses. This does not permit offline sign-in or token renewal. Native exchange still requires live policy. A saved Selection does not confirm a usable Replica.

On Linux, after the frontend setup below, run `pnpm --filter @ofsdk/password-manager test:native-vault`. The Ubuntu Chromium CI check uses the same command. The tests resume pending pairing after a reload in Management Join and approve the same Device as an administrator of the existing Installation. They select the receiving Device’s vault and identity Resources in Management Storage. They block browser HTTP and WebSocket traffic to the accepting Node’s Storage and verify that the original master password unlocks the selected vault through the joined Node. After a clean shutdown and cold restart with the authority down, a SQL probe in an empty Chromium profile pulls the retained Replica with an unexpired token. The existing Password Manager profile locks and unlocks its local vault and checks the disconnected edit without a new sign-in. The tests verify native convergence after reconnect, and that learned revocation blocks a later exchange of a write already staged on the joined Replica without erasing the delivered browser copy. These checks do not qualify other topologies or every revocation race.

### Run browser vault sync acceptance locally

Use a Unix host with the [development toolchain](../../CONTRIBUTING.md), `wasm-pack`, the `wasm32-unknown-unknown` Rust target, and Playwright Chromium with its OS dependencies. Run from the repository root:

```sh
pnpm install --frozen-lockfile --ignore-scripts
pnpm frontend:prepare
pnpm exec playwright install chromium
pnpm --filter @ofsdk/password-manager test:sync
```

These tests use OpenSSL to create a temporary certificate and start their own loopback HTTPS listeners. They do not need Portless or system trust changes. If the default backend ports (18420–18424) are busy, set `OF_SYNC_PORT_BASE` to a free range. The tests build the Node and use temporary data, not development data.

## Shared vaults

A vault owner invites another User by their sign-in subject in the vault's **Settings**. New invitations give read and write access to that vault only. Password Manager does not change existing grants. A member signs in, unlocks an account vault with their own master password, and opens **Switch vault** to accept the invitation. The first acceptance submits their account public key. The owner leaves the vault unlocked so Password Manager can protect its key for the member and publish it to Storage. When the invitation is ready, the member accepts it again. Password Manager restores the shared vault by its Storage Resource ID and opens it in the same unlock session. The member can switch between it and their owned vaults without a password prompt. **Lock vault** locks them all. The owner's password is never used.

A read-only member's write is denied by the server, and the application shows that denial instead of losing the edit. A member's password change re-wraps only their own identity key, so the vault data, the owner's access, and the other members are untouched. A revoked member's later exchange is denied, and their local copy stays usable offline, which matches the documented no-erasure policy.

## Vault format and development data

Every vault lives in its own local SQL database. The first unlinked local vault uses `password-manager.vault`. New account vaults and other local vaults use `password-manager.vault.<vault ID>`. Linking preserves the local database and uses its name as the Storage creation key. Local names are a local choice, so the same vault can carry a different local name on another device.

The User identity record lives in a separate database, `password-manager.identity.<hash>`. Vault bindings, lock settings, and the extension sign-in are in the `password-manager.local` KV database. The device identity, approvals, and Room are in `password-manager.peer`. It stores the RSA-OAEP public key and a private key encrypted with AES-256-GCM. The master password and the identity record's salt and iteration count derive that wrapping key with PBKDF2-SHA-512.

Each vault has one random 256-bit vault key. Secrets and folders use AES-256-GCM with a fresh nonce per record. Lock settings are local to each unlock identity on this device and are not part of vault history. Each protected vault key row holds the vault key and its vault context encrypted to one User's public key. The row does not store the User subject. Unlock derives the wrapping key from the password, decrypts the identity private key, then uses that private key to recover the vault key from a protected row.

The app accepts only the current vault database schema. It does not migrate retired formats. The app refuses unsupported vault data without changes. Keep the original vault and use the app version that created it.

To reset the development fixture, sign out, lock the vault, and close every other Password Manager tab for this origin. Then run this in the current app tab's browser console. The reset lists and removes every local vault database, its SQL sync journal, and its merge-candidate databases. It stops without deleting anything if pending sync recovery exists. Resolve that recovery before you retry. Type the confirmation phrase to continue. Reload the app after the reset.

```js
const primaryVault = "password-manager.vault";
const suffix = (name) => name.slice("ofdb:sql:".length);
const storedNames = (await indexedDB.databases())
  .map(({ name }) => name)
  .filter((name) => typeof name === "string");
const vaultNames = storedNames
  .filter((name) => name.startsWith("ofdb:sql:"))
  .map(suffix)
  .filter((name) => name === primaryVault || name.startsWith(`${primaryVault}.`));
if (vaultNames.length === 0) {
  throw new Error("No local vault database found. Nothing to reset.");
}
const confirmation = `RESET ${vaultNames.length} VAULT DATABASE(S) AND SYNC RECOVERY`;
if (prompt(`Type "${confirmation}" to continue`) !== confirmation) {
  throw new Error("Reset cancelled.");
}

const journalNameFor = (databaseName) => `of:sql:sync:${databaseName}`;
const pendingPublication = async (journalName) => {
  const journal = await new Promise((resolve, reject) => {
    const request = indexedDB.open(journalName);
    request.onupgradeneeded = () => request.transaction?.abort();
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
  try {
    if (!journal.objectStoreNames.contains("publication")) {
      throw new Error("The sync journal is not recognized. Nothing was deleted.");
    }
    return await new Promise((resolve, reject) => {
      const count = journal
        .transaction("publication", "readonly")
        .objectStore("publication")
        .count();
      count.onsuccess = () => resolve(count.result);
      count.onerror = () => reject(count.error);
    });
  } finally {
    journal.close();
  }
};

const candidatePrefix = "ofdb:sql:of:sql:publication:";
const resetNames = new Set();
for (const databaseName of vaultNames) {
  const journalName = journalNameFor(databaseName);
  if (storedNames.includes(journalName)) {
    const pending = await pendingPublication(journalName);
    if (pending !== 0) {
      throw new Error(
        `${journalName} has pending sync recovery. Resolve it first. Nothing was deleted.`
      );
    }
    resetNames.add(journalName);
  }
  for (const name of storedNames) {
    if (!name.startsWith(candidatePrefix)) continue;
    const suffixValue = name.slice(candidatePrefix.length);
    const separator = suffixValue.lastIndexOf(":");
    if (separator < 0) continue;
    try {
      const key = JSON.parse(suffixValue.slice(0, separator));
      if (Array.isArray(key) && key.length === 3 && key[0] === databaseName) {
        resetNames.add(name);
      }
    } catch {
      continue;
    }
  }
  resetNames.add(`ofdb:sql:${databaseName}`);
}
for (const name of resetNames) {
  await new Promise((resolve, reject) => {
    const request = indexedDB.deleteDatabase(name);
    request.onsuccess = resolve;
    request.onerror = () => reject(request.error);
    request.onblocked = () => reject(new Error("Close all Password Manager tabs first"));
  });
}
console.log(`Removed ${vaultNames.length} vault database(s):`, vaultNames.join(", "));
```

This reset leaves the local User identity databases, local settings, and Room intact. It does not delete remote Storage Resources. Use a fresh browser profile to test setup from scratch.

## Device settings

Open **Settings → Devices**. No account or unlocked vault is required. Use the same Password Manager HTTPS origin on both devices, and use a different browser profile or browser for the second Device. Tabs in one browser profile share one Device identity and cannot pair with each other.

- Select **Add a device**. On your other device, scan the QR code or open the invite link. On the first device, check the device code, keep or edit the suggested name, and select **Confirm device**. Pairing shares a short device label, such as Linux desktop or Android phone, not the full browser identifier. Keep the invite private. It expires after 5 minutes. The link does not contain the 12-word sync code. The inviting device sends it encrypted after you confirm the other device. If the other browser uses a different code, it asks before switching sync chains. The app host can still see any connection server credentials in the link.
- To enter a code without an invitation, open **Use a sync code instead**. Joining by code does not approve devices. The invitation handles both setup and approval.
- The sidebar shows sync icons. Settings names the Room vault and shows sync results and recovery steps. A completed exchange does not confirm that every device has the latest changes. The vault selector has no manual connect, restore, merge, attach, or sync controls.
- To approve a device on this browser only, open **Advanced connection settings → Manual device approval**, paste its public key, review the fingerprint, and confirm. Labels and approvals stay local. You can remove an offline device. If a removal cannot be saved, the current tab blocks that key and asks you to retry. Reopen other tabs to pick up saved changes.
- Open **Device options** to see its device code, rename it on this device, or remove it. Presence is an unverified hint, not a connection or an approval. Approved devices exchange encrypted vault history on their own; there is no sync button.
- Pairing needs no server address. The published app uses the project's [signaling server](../../services/signaling-server/README.md#public-service) so that devices can find each other. It does not receive app data. To use another server, open **Advanced connection settings** and save its **Signaling URL**. Enter the base URL with its mount path if it has one, for example `wss://signal.example.com` for standalone or `wss://node.example.com/signaling` for Unified. If the server requires credentials, enter them in the **Username** and **Password** fields; they are saved in this browser profile. The app checks a server before it saves the URL. **Use default server** removes the saved URL. An invitation carries its server to the other device. If you join by typing a sync code, save the same URL on both devices. If the server does not answer, the Devices page says so; devices that are already connected stay connected.
- If the page reports that the networks between the devices did not connect, try both devices on the same Wi-Fi. There is no relay. You can keep working on each device. See [direct peer transport](../../packages/sdk/direct-peer-transport.md#servers).

Password Manager keeps its device identity, approvals, and Room in its own `password-manager.peer` database. The identity is a nonextractable Ed25519 key. Another app on the same origin has separate ones, so pair each app. This does not protect them from compromised same-origin code. Clearing browser site data removes the device identity, approvals, and sync code. Pairing does not create a vault, add an Installation Device, or attach a store.

### Direct vault sync

On both devices, use the same sync code and approve the other device. **Create a new room** or **I have a sync code** binds one local vault database to that Room. The binding persists after restart. Use **Start a new sync chain** to move the bound vault to a different Room. For a shared vault, both Users open the same vault before they bind it to the Room. Binding keeps the existing Storage attachment and Resource ID. Both paths use the same local vault and can transfer encrypted history while it is locked. Neither path needs the master password or vault key. Other databases keep their Storage attachments. A retained database without known local provenance cannot bind to a Room. To move supported items to a vault that can bind to a Room, use [Bitwarden transfer](#bitwarden-transfer).

Vault history sync starts when approved devices are online in the same Room. When you create a Room for an owned vault while signed out, its creator can also send the password-encrypted local identity to an approved device that has no local identity. The receiving device stores it separately from the vault and still needs the vault password. Pair only devices you trust with that encrypted identity. Rooms do not replace an existing identity or transfer signed-in User identities. Use Storage to restore signed-in User identities.

## Local development

Use the toolchain versions in `rust-toolchain.toml`, `.nvmrc`, and the root contributor guide. From the repository root:

```bash
pnpm install --frozen-lockfile --ignore-scripts
pnpm frontend:prepare
pnpm apps:dev
```

`pnpm frontend:prepare` builds local SQL/filesystem WASM and generated workspace dependencies. No sibling `ofdb` checkout is used.

Local vault use needs no service configuration. Use the [default Node setup](../../README.md#local-backend) to enable sign-in. Sign-in uses the ready Installation from the Node at `PUBLIC_UNIFIED_ORIGIN`. Set an origin only, with an optional port and no path. The local default is `https://unified.localhost:1355`; Portless also matches the worktree name and proxy port. A deployed example is `https://node.example.com:3444`. If setup is incomplete, the sign-in page links to `PUBLIC_NODE_SETUP_URL` (default: `https://management.localhost:1355/setup`; Portless supplies the matching app URL). The Node must publish the selected IdP and Storage bases and permit the Password Manager origin to read its status. The selected Installation must permit that origin to use IdP and Storage APIs and provide the existing sign-in and consent UI. Unified Create configures access for the Password Manager origin. After Join, the existing Installation must permit that origin.

For a new OAuth Client, sign in as a User allowed to register it. Select **Accept** to register Password Manager, then **Allow** to grant access. The Application URI defaults to the URL that Password Manager is deployed at, including its path. An explicit fixed-client deployment can set `PUBLIC_OIDC_CLIENT_ID`, `PUBLIC_OIDC_APPLICATION_URI`, `PUBLIC_IDP_BASE_URL`, and `PUBLIC_STORAGE_URL` (or `PUBLIC_STORAGE_BASE_URL`). Test launchers set fixture Client values; do not use those values for an Installation created by Node setup.

Create new vault always starts as a local operation. When signed in, the same automatic synchronization process uploads it in the background.

Run `pnpm --filter @ofsdk/password-manager test:offline` after preparing workspace dependencies and installing Playwright Chromium. It serves the production build on loopback and checks signed-out notices and offline vault reopen with a real service worker. No Sync Server is required.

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

To build a debug APK, prepare the frontend as above. Install JDK 21, Android SDK Platform 36, Build Tools 36, Platform Tools, and the NDK. Set `JAVA_HOME` and `ANDROID_HOME` to the JDK and SDK directories. Start an x86_64 emulator. Run from the repository root.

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

## Chrome extension

Create a master password in the popup on first use. After setup or unlock, choose a vault or create one with a name. The popup and full extension tab use the same worker unlock session.

The web build and the Chrome extension (Manifest V3) are separate targets sharing one app. `build` is the web app with plain `@sveltejs/adapter-static`. `build:chrome-extension` sets `BUILD_TARGET=chrome-extension`, which switches `svelte.config.js` to `scripts/extension-adapter.mjs`: it extracts the SvelteKit bootstrap into an external script (extension pages forbid inline scripts), renames the `_app` asset dir to `app` in the extension output only (Chrome reserves `_`-prefixed names inside extension directories; the web build keeps `_app`), and copies `extension/` (`manifest.json` with the `wasm-unsafe-eval` CSP needed for the WASM bundles, plus icons) into `build-extension/`. `src/hooks.ts` maps `/index.html` to the SPA root. The app detects extension pages with `isExtension` in `src/lib/shared/runtime.ts`, tags `<html>` with `extension` (plus `extension-popup` inside the action popup) in `src/hooks.client.ts`, and skips web service-worker offline setup there. The popup is sized via `html.extension-popup` (380px wide, 480px min-height) in `@ofsdk/ui/base.css`; narrow windows generally get a 320px minimum width on `html, body`, so small screens are handled app-wide rather than per-target.

```bash
pnpm --filter @ofsdk/password-manager build:chrome-extension
# Then in Chrome: chrome://extensions → Load unpacked → select apps/password-manager/build-extension
```

Extension pages are file-based, so there is no SPA fallback: reloading a client-side route (for example `/vault`) fails; reopen through `index.html`, as the popup always does. The background worker owns the unlocked vault session and can resume it when Chromium restarts the worker. The extension origin has its own IndexedDB, separate from the web app. Use [Bitwarden transfer](#bitwarden-transfer) to move supported items between them.

To synchronize through Storage, open **Settings → Sync Server**, save the **Sync Server URL**, and select **Sign in to sync**. Chromium opens the server sign-in in a tab. After consent, the callback returns to the extension. The worker saves the Sync Server URL and OIDC client state in extension-origin IndexedDB. This includes the PKCE verifier keyed by OAuth state during sign-in, and the token response (access, ID, and refresh tokens when issued) afterward. These values are not encrypted by the vault. Content scripts cannot read this store. **Sign out** removes the saved session, stops Storage exchange, and locks the local vault. The master password and decrypted items are not retained. The resume capability contains vault key material and is never written to durable storage or available to content scripts. The extension ID determines its OAuth Application identity. Use the same extension ID in each profile that should synchronize the same vault. One verified Sync Server account can sync the extension profile. Signing out does not release that binding. Use a separate Chrome profile for a different account. Shared-vault grants are managed in the web app, not the extension.

The SDK runs exchange on local database commits and worker wake events, such as a message, an existing alarm, or browser startup. Worker sleep can pause exchange. The extension does not poll, renew tokens on a timer, or promise continuous delivery. An owned vault keeps its Storage attachment when you pair it with a device. Run `pnpm --filter @ofsdk/password-manager test:extension-sync` to test the unpacked Chromium build against a fresh Sync Server. CI runs this as a separate step in the Extension acceptance job.

In **Settings → Automatic lock**, choose 1, 5, 15, or 30 minutes of inactivity, or **Browser session**. Browser session means **lock when Chromium ends the browser session**, not when the popup closes or the worker stops. An unexpired timed unlock also resumes after a worker stop. Chromium keeps the capability and deadline in trusted `chrome.storage.session` and clears them on browser restart. The worker checks the saved deadline before granting access and extends it on popup input and user-initiated fill, save, and command activity. Badge and status checks do not extend it. Use **Lock vault** to end the session now.

Timed mode uses an in-memory timer and a one-shot Chromium alarm. Browser-session mode schedules no alarm, and neither mode uses periodic keep-alive. The [Chromium 156.0.8078.4 source](https://chromium.googlesource.com/chromium/src/+/refs/tags/156.0.8078.4/extensions/browser/api/alarms/alarms_api_constants.h) sets a 1-second minimum for unpacked and packed Manifest V3 alarms. This is a floor, not a delivery guarantee. [Chrome's alarm documentation](https://developer.chrome.com/docs/extensions/reference/api/alarms) notes that delivery can be late and does not wake a sleeping device. The first worker request after an expired deadline cannot extend the session. Worker termination retires in-flight requests; the next worker checks the saved capability before resuming.

In the popup, select **Open full app in a tab** to use the same extension vault in a larger window. When the vault is unlocked and the active tab matches saved logins, **Autofill** shows suggestions above **Search items**. The worker returns only item IDs, names, and usernames for the suggestions, not passwords. Suggestions refresh when the active tab changes, a tab reports navigation or load updates, or the vault session changes. Select **Fill** to fill a login. Search and filters remain available. The worker checks the current top-level HTTP(S) document before fill and refuses a mismatched site or stale target. Fill requires a detected login form and does not submit it. If there is more than one form, focus a field in the intended form first.

Beside a form with a usable `autocomplete="new-password"` field, select **Password Manager — Generate password** to fill its first new-password field. Enter any confirmation yourself. A trusted same-origin POST submit can offer to save the generated password if the form identifies the username with `autocomplete="username"` and any new-password confirmation matches. The extension does not fill a stored login into the new-password field or save without confirmation.

Use **Alt+Shift+L** to open the fill menu or **Alt+Shift+G** to generate into a focused field. Chrome can change or decline these default shortcuts; see `chrome://extensions/shortcuts`. You can also right-click a text, search, or password input and select **Generate password**. On the **Generate** page, set **Length** and select **Use this length for browser fill**. Browser fill uses all default character sets and a length of 20 unless you save another length. It does not unlock the vault or save the password. It only works in usable inputs on top-level HTTP(S) pages and does not truncate passwords to fit a field.

On top-level HTTP and HTTPS pages, choose **Password Manager** beside a detected login form, then choose a matching login. The extension checks the current tab URL again before it releases the selected credentials. Fill does not submit the form. A separate **Submit login** action is available for same-origin POST forms that target the current page; site validation and policy still apply. Chromium tab access lets the worker verify the tab URL and set its match-count badge. Form detection is heuristic. Local Chromium fixtures cover this behavior, including a strict CSP page. Live sites and other browsers are not qualified.

In an unlocked vault, a trusted user submit of a detected same-origin POST login form can show **Save login** or **Update login**. Choose a name and folder for a new item, or choose **Not now** to discard the offer. An accepted update keeps the old password in the item's history. Submitted credentials stay in memory until the offer is used, dismissed, or expires. The extension does not delay navigation. It can carry the offer in the same tab through one same-origin server redirect that commits within five seconds of submission. The offer expires after 30 seconds. Cross-origin hops, client-side redirects, and later navigation do not carry the offer. A prompt does not prove that the site accepted the login. Only local Chromium fixtures cover this behavior; real sites and other browsers are not qualified.

The manifest requests `storage` for the browser-fill preference, `unlimitedStorage` for the local vault database, `alarms` for timed lock, and `contextMenus` for password generation. `tabs` lets the worker read the current tab URL even without a toolbar click, for fill and badge updates. `activeTab` only gives temporary access after a user gesture and does not cover passive badge updates. `webNavigation` lets the worker check the active top-level document before it sends a fill action. Sign-in uses a tab and an extension callback, not the `identity` permission.

Chromium injects the declared content script into top-level HTTP(S) pages. This is broad site access for that script and can produce a site-access warning even though the manifest has no `host_permissions` or `optional_host_permissions`. Those keys grant separate origin access, for example cross-origin requests from extension pages or programmatic injection with the `scripting` permission. The callback resource declaration lets matching pages load `callback.html`; it does not grant the extension access to those origins.

Run `pnpm --filter @ofsdk/password-manager test:extension` to build the extension and load it unpacked in headless Chromium. It checks the produced manifest and verifies that a vault item and the lock setting survive replacing the unpacked files with a higher-version build at the same path and restarting with the same profile. By default, the old version uses the same bundle and storage format. The suite also checks the per-tab badge on local fixture pages and checks that Chromium registers both shortcuts. The default command and context menu tests invoke registered handlers, not native browser controls. The suite stops the real worker through Chromium diagnostics. It needs no Sync Server and no network beyond loopback. CI runs it in the Extension acceptance job. This does not qualify store install warnings, store updates, or other browsers.

For an update comparison with the original popup-only build, build commit `48461cc9ee7e250b5fc6093df8f417f66fdc3af3` in a detached worktree. In that worktree, run `pnpm install --frozen-lockfile --ignore-scripts`, `pnpm exec turbo run build --filter='@ofsdk/password-manager^...'`, and `pnpm --filter @ofsdk/password-manager build:chrome-extension`. Set `OF_EXTENSION_PREVIOUS_BUILD` to the absolute path of that worktree's `apps/password-manager/build-extension` when you run `test:extension` in the current checkout. The test copies the old build without changing its manifest or files.

On Linux with X11 and `xdotool` installed, run `OF_EXTENSION_XDOTOOL=xdotool xvfb-run -a pnpm --filter @ofsdk/password-manager test:extension` to also test browser delivery of **Alt+Shift+L**. This test sends X11 key events to headed Chromium and checks that the fill menu opens. It does not test native context menu selection.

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

`test:share` starts a fresh Unified Node and uses two distinct Users with different vault master passwords. In Chromium it tests a new full-access invitation, rejection of a duplicate invitation over an existing read-only grant, account vault switching and lock, and isolation from the owner's other vault. It also blocks Storage exchange while an edit reaches the locked member directly. The member then delivers that edit through the original Resource to a third, server-only profile. The test checks the reverse handoff and convergence after both Users edit offline. It does not qualify native, extension, or WAN sharing.
