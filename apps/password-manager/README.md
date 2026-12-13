# Password-manager reference application

This Svelte application demonstrates the platform's north-star workflow. It is intentionally small and is **not a qualified production password manager**.

## Current local behavior

- Vaults use the browser `@ofsdk/sql` package and IndexedDB.
- Core local vault operations do not require an IdP account or Storage service.
- Search and filters work together. Select an item name to view its details, move it to an existing folder, or choose **Edit**. Details appear beside the list on desktop and below it on narrow screens. Login details show password history. **Launch** opens a valid HTTP or HTTPS website in a new tab.
- Use **Vault**, **Trash**, and **Settings** in the desktop sidebar or mobile bottom bar. Lock the vault from the sidebar or mobile header. Sign in to sync from the vault selector or Settings if the database is not bound to direct sync.
- Secrets, folders, and lock settings use AES-256-GCM with a fresh random 12-byte nonce per record and the in-memory Account Encryption Key. PBKDF2-SHA-512 with 600,000 iterations derives the key that unwraps the account key from the master password.
- The account key envelope stores a base64 SPKI RSA-OAEP public key (2048-bit minimum, SHA-256) and an AES-256-GCM-encrypted PKCS#8 private key. The imported private key stays in the unlocked handle and is cleared on close.
- Press Enter to create or unlock a vault. The create form shows the master-password rule before submission.
- Vault names are not encrypted. The locked selector shows them, and a Sync Server that stores the vault can read them. Item names, folder names, passwords, and notes stay encrypted. The backup file keeps the vault name encrypted too.
- Protected values start masked. Use **Show** to reveal one field. Changing a populated hidden custom field to another type asks before clearing its draft value. Saved secure notes also start masked in the editor. Copy feedback does not include the value. The application does not clear the clipboard automatically.
- A confirmed inactivity timeout save starts a new deadline for the unlocked vault. Unlock loads the saved setting from the encrypted vault. Returning to the vault selector with the browser Back button ends the unlocked session.
- Leaving a dirty item draft asks for confirmation. Locking does not ask: it clears the decrypted view and discards unsaved edits. A save already written to local storage can still be present after unlock.
- Browser local storage is not an encrypted backup. Keep a separate encrypted backup and verify recovery in a clean browser profile.
- To back up an unlocked vault, use **Download encrypted backup** in Settings. To import a current encrypted backup, use **Restore encrypted backup** in the selector and enter the password used to make it. Restore does not overwrite an existing vault.
- Items stay in Trash until you restore them or confirm permanent deletion. There is no automatic deletion. Permanent deletion does not change existing backups.

Use test secrets only. Do not infer production cryptographic, browser, or remote synchronization qualification from local CRUD tests.

## Signed-in Storage synchronization

After sign-in, if the vault database is not bound to a direct Room, Password Manager selects Storage for that database and attaches the same open persistent SQL `Database` to `@ofsdk/sdk`; it does not pass the database name a second time. The SDK uses the verified User/Application Storage session to upload local encrypted history, restore remote history, or merge independent histories. It then keeps the SQL exchange active in the background. Local-only vault use and encrypted-file backup restoration remain available. The application does not configure Devices, Management, Selection, or Resource placement.

The desktop sidebar and Settings show live sync status. The app configures one SDK-wide sync status callback and owns status display and notice policy. The vault selector has no manual connect, restore, merge, attach, or sync controls. Signing out stops exchange without deleting local vaults. If credential cleanup fails, retry sign-out without clearing browser data. Guarded first-upload, restore, merge, revision, and publication checks remain active; the application automates the workflow, not the safety checks.

Storage authorizes browser WebSocket sync in the current User/Application Resource namespace. The SDK uses the exact local Database name `password-manager` as the Storage creation key. It does not probe retired creation keys or migrate Resources. Device Selection remains part of native Device-to-Device replication, not Password Manager browser sync.

Automated real-backend Chromium acceptance starts a fresh local unified owner composition with one User and the Password Manager Application. It verifies encrypted first upload, changed remote ciphertext after edits, clean-profile restore, offline edit/deletion merge, no Device Selection request, and sign-out with no further app token exchanges or remote change. It reads SQL rows through authorized Storage operations and checks isolated server persistence for raw test secrets and the master password. This qualifies only that local Chromium workflow. A successful attach alone is not proof of synchronization. It does not qualify production password-manager behavior, other browser engines, continuous remote delivery, durable replay, or native two-Device convergence.

## Vault format and development data

The current app uses the local SQL Database name and Storage creation key `password-manager`. New secret, folder, and lock-setting records are encrypted with the Account Encryption Key, which the master-password-derived key wraps in the vault authentication record. That envelope also stores the RSA public key and the Account-Key-encrypted private key. The app accepts only the current vault database schema. It does not migrate databases that stored the vault name only in the authentication record. Encrypted backups use format v5 and preserve the Account Encryption Key envelope; the importer accepts only this format. Unsupported vault data and backups are refused without changes. Keep the original vault or backup and use the app version that created it.

To reset the development fixture, sign out, lock the vault, and close every other Password Manager tab for this origin. Then run this in the current app tab's browser console. The reset removes the current database, its SQL sync journal, and its merge-candidate databases. It stops without deleting anything if pending sync recovery exists. Resolve that recovery before you retry. Type the confirmation phrase to continue. Reload the app after the reset.

```js
const databaseName = "password-manager";
const confirmation = `RESET ${databaseName} AND SYNC RECOVERY`;
if (prompt(`Type "${confirmation}" to continue`) !== confirmation) {
  throw new Error("Reset cancelled.");
}

const databaseNames = (await indexedDB.databases())
  .map(({ name }) => name)
  .filter((name) => typeof name === "string");
const journalName = `of:sql:sync:${databaseName}`;
if (databaseNames.includes(journalName)) {
  const journal = await new Promise((resolve, reject) => {
    const request = indexedDB.open(journalName);
    request.onupgradeneeded = () => request.transaction?.abort();
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
  if (!journal.objectStoreNames.contains("publication")) {
    journal.close();
    throw new Error("The sync journal is not recognized. Nothing was deleted.");
  }
  const pending = await new Promise((resolve, reject) => {
    const request = journal
      .transaction("publication", "readonly")
      .objectStore("publication")
      .count();
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
  journal.close();
  if (pending !== 0) {
    throw new Error("Pending sync recovery exists. Resolve it first. Nothing was deleted.");
  }
}

const candidatePrefix = "ofdb:sql:of:sql:publication:";
const candidates = databaseNames.filter((name) => {
  if (!name.startsWith(candidatePrefix)) return false;
  const suffix = name.slice(candidatePrefix.length);
  const separator = suffix.lastIndexOf(":");
  if (separator < 0) return false;
  try {
    const key = JSON.parse(suffix.slice(0, separator));
    return Array.isArray(key) && key.length === 3 && key[0] === databaseName;
  } catch {
    return false;
  }
});

const resetNames = [
  ...(databaseNames.includes(journalName) ? [journalName] : []),
  ...candidates,
  `ofdb:sql:${databaseName}`,
];
for (const name of new Set(resetNames)) {
  await new Promise((resolve, reject) => {
    const request = indexedDB.deleteDatabase(name);
    request.onsuccess = resolve;
    request.onerror = () => reject(request.error);
    request.onblocked = () => reject(new Error("Close all Password Manager tabs first"));
  });
}
```

This reset affects only the local `password-manager` database. It does not delete a remote Storage Resource. Test runs use isolated browser profiles.

## Device settings

Open **Settings → Devices**, or **Device settings** from the vault selector. No account or unlocked vault is required. The signaling URL defaults to the Unified server path. Set and save the same trusted [signaling URL](../../services/signaling-server/README.md) on both devices. Use the same Password Manager HTTPS origin on both devices. Use a different browser profile or browser for the second Device. Tabs in one browser profile share one Device identity and cannot pair with each other.

- Select a private Room first. On the first device, choose **Create private Room** and copy the 12-word phrase. On the other device, enter the same phrase and choose **Use this Room**. A Room is private: the phrase never leaves the device, only the derived Room ID reaches signaling, and the phrase is not stored, so keep it if you want to add more devices later. One Room never changes. Do not reuse a vault recovery phrase.
- On the first device, **Create invitation**. On the second device, scan the QR code in Settings or open the link. Both devices must use the same private Room. Only the first device compares the fingerprint and approves the new device; the second device needs no confirmation because it opened that invitation. Invitations expire after five minutes. Create a new invitation after a disconnect. If only one device approved, its approval stays until removed.
- To approve a device on this browser only, paste its public key, review the fingerprint, and confirm. Labels and approvals stay local. You can remove an offline device. If a removal cannot be saved, the current tab blocks that key and asks you to retry. Reopen other tabs to pick up saved changes.
- The Settings page shows a fingerprint for each approved device and its Rooms presence and connection state. Presence is an unverified hint, not a connection or an approval. Approved devices exchange encrypted vault history on their own; there is no sync button.

The application SDK peer store keeps a nonextractable Ed25519 device identity in origin-local IndexedDB. This does not protect it from compromised same-origin code. Clearing browser site data removes the device identity and approvals. Pairing does not create a vault, add an Installation Device, or attach a store.

### Direct vault sync

On both devices, select the same Room and approve the other device. Select **Allow direct vault sync** to bind the local vault database to that Room. Room selection and device approval alone do not share vault data. This choice applies to all encrypted vault history in this profile. It persists after restart and does not permit a Room change or attach signed-in Storage. A database already set to Storage cannot switch to direct sync. A retained database without known local provenance can still use Storage, but cannot bind to a direct Room. To use direct sync instead, export an encrypted backup and import it in a new browser profile. There is no fallback or automatic transfer between modes.

Sync is automatic. Both devices keep Password Manager open; a vault can stay locked. Each approved device connects on its own while both share the Room, and each reconnect or new Room presence wakes the exchange again. To restore on a clean profile, approve both devices, allow direct sync in the same Room, and keep both devices open. Open the restored vault from the selector with its existing master password. Offline edits merge after both devices come back online.

To test against the real service, prepare the frontend dependencies, install Playwright Chromium, and run:

```sh
cargo build --locked -p signaling-server
pnpm --filter @ofsdk/password-manager test:devices
```

Set `SIGNALING_SERVER` to an absolute executable path to reuse a built binary. The test serves the production build and signaling on loopback. It uses two isolated Chromium profiles to check pairing, locked-vault restore, offline merge, and mode isolation. A simulated camera stream checks QR decoding.

## Local development

Use the toolchain versions in `rust-toolchain.toml`, `.nvmrc`, and the root contributor guide. From the repository root:

```bash
pnpm install --frozen-lockfile --ignore-scripts
pnpm frontend:prepare
pnpm apps:dev
```

`pnpm frontend:prepare` builds local SQL/filesystem WASM and generated workspace dependencies. No sibling `ofdb` checkout is used.

Local vault use needs no service configuration. Use the [default Node setup](../../README.md#local-backend) to enable sign-in. Sign-in uses the ready Installation from the Node at `PUBLIC_UNIFIED_ORIGIN`. Set an origin only, with an optional port and no path. The local default is `https://unified.localhost:1355`; Portless also matches the worktree name and proxy port. A deployed example is `https://node.example.com:3444`. If setup is incomplete, the sign-in page links to `PUBLIC_NODE_SETUP_URL` (default: `https://of.localhost:1355/setup`; Portless supplies the matching app URL). The Node must publish the selected IdP and Storage bases and permit the Password Manager origin to read its status. The selected Installation must permit that origin to use IdP and Storage APIs and provide the existing sign-in and consent UI. Unified Create configures access for the Password Manager origin. After Join, the existing Installation must permit that origin.

For a new OAuth Client, sign in as a User allowed to register it. Select **Accept** to register Password Manager, then **Allow** to grant access. The Application URI defaults to the Password Manager origin. An explicit fixed-client deployment can set `PUBLIC_OIDC_CLIENT_ID`, `PUBLIC_OIDC_APPLICATION_URI`, `PUBLIC_IDP_BASE_URL`, and `PUBLIC_STORAGE_URL` (or `PUBLIC_STORAGE_BASE_URL`). Test launchers set fixture Client values; do not use those values for an Installation created by Node setup.

Create new vault always starts as a local operation. When signed in, the same automatic synchronization process uploads it in the background.

Run `pnpm --filter @ofsdk/password-manager test:offline` after preparing workspace dependencies and installing Playwright Chromium. It serves the production build on loopback and checks signed-out notices and offline vault reopen with a real service worker. No Sync Server is required.

The browser must allow IndexedDB, Web Crypto, and the relevant service-worker/cache APIs for offline delivery. SQL synchronization does not require Web Locks. Use HTTPS or a secure loopback development context.

## Chrome extension

The web build and the Chrome extension (Manifest V3) are separate targets sharing one app. `build` is the web app with plain `@sveltejs/adapter-static`. `build:chrome-extension` sets `BUILD_TARGET=chrome-extension`, which switches `svelte.config.js` to `scripts/extension-adapter.mjs`: it extracts the SvelteKit bootstrap into an external script (extension pages forbid inline scripts), renames the `_app` asset dir to `app` in the extension output only (Chrome reserves `_`-prefixed names inside extension directories; the web build keeps `_app`), and copies `extension/` (`manifest.json` with the `wasm-unsafe-eval` CSP needed for the SQL WASM bundle, plus icons) into `build-extension/`. `src/hooks.ts` maps `/index.html` to the SPA root. The app detects extension pages with `isExtension` in `src/lib/shared/runtime.ts`, tags `<html>` with `extension` (plus `extension-popup` inside the action popup) in `src/hooks.client.ts`, and skips web service-worker offline setup there. The popup is sized via `html.extension-popup` (380px wide, 480px min-height) in `@ofsdk/ui/base.css`; narrow windows generally get a 320px minimum width on `html, body`, so small screens are handled app-wide rather than per-target.

```bash
pnpm --filter @ofsdk/password-manager build:chrome-extension
# Then in Chrome: chrome://extensions → Load unpacked → select apps/password-manager/build-extension
```

Extension pages are file-based, so there is no SPA fallback: reloading a client-side route (for example `/vault`) fails; reopen through `index.html`, as the popup always does. The extension has no background worker yet; vault data lives in the extension origin's IndexedDB, separate from the web origin. Run `pnpm --filter @ofsdk/password-manager test:extension` to build and load the extension in Chromium and verify vault create/unlock.

## Reference-app scope

The platform milestones need basic encrypted CRUD, lock/unlock, backup/recovery, OIDC sign-in, Resource synchronization, and offline restart. The reference app is not a qualified production password manager.

Do not add a second synchronization or identity model for this application. Use the public `@ofsdk/sql` browser facade and `@ofsdk/sdk`.

## Checks

```bash
pnpm --filter @ofsdk/password-manager test
pnpm --filter @ofsdk/password-manager check
pnpm --filter @ofsdk/password-manager test:offline
pnpm --filter @ofsdk/password-manager test:extension
pnpm --filter @ofsdk/password-manager test:sync
```

Offline checks use a production build and a real service worker. They do not replace remote synchronization qualification. Run `test:sync` with the Portless proxy running on the configured port and Playwright Chromium installed; it builds `unified-server`, starts a fresh owner composition, and exercises the public Management and Password Manager workflows. This acceptance covers Chromium only. Record failures and qualification limits in CI results rather than claiming success from unit tests.
