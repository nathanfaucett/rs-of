# Password-manager reference application

This Svelte application demonstrates the platform's north-star workflow. It is intentionally small and is **not a qualified production password manager**.

## Current local behavior

- Vaults use the browser `@ofsdk/sql` package and IndexedDB.
- Core local vault operations do not require an IdP account or Storage service.
- Search and filters work together. Select an item name to view its details, move it to an existing folder, or choose **Edit**. Details appear beside the list on desktop and below it on narrow screens. Login details show password history. **Launch** opens a valid HTTP or HTTPS website in a new tab.
- Use **Vault**, **Trash**, and **Settings** in the desktop sidebar or mobile bottom bar. Lock the vault from the sidebar or mobile header. Sign in to sync from the vault selector or Settings if the database is not bound to direct sync.

- Press Enter to create or unlock a vault. The create form shows the master-password rule before submission.
- Vault names are not encrypted. The locked selector shows them, and a Sync Server that stores the vault can read them. Item names, folder names, passwords, and notes stay encrypted. The backup file keeps the vault name encrypted too.
- Protected values start masked. Use **Show** to reveal one field. Changing a populated hidden custom field to another type asks before clearing its draft value. Saved secure notes also start masked in the editor. Copy feedback does not include the value. The application does not clear the clipboard automatically.
- A confirmed inactivity timeout save starts a new deadline for the unlocked vault. Unlock loads the saved setting from the encrypted vault. Returning to the vault selector with the browser Back button ends the unlocked session.
- Leaving a dirty item draft asks for confirmation. Locking does not ask: it clears the decrypted view and discards unsaved edits. A save already written to local storage can still be present after unlock.
- Browser local storage is not an encrypted backup. Keep a separate encrypted backup and verify recovery in a clean browser profile.
- To back up an unlocked vault, use **Download encrypted backup** in Settings. To import a current encrypted backup, use **Restore encrypted backup** in the selector and enter the password used to make it. Restore does not overwrite an existing vault.
- Items stay in Trash until you restore them or confirm permanent deletion. There is no automatic deletion. Permanent deletion does not change existing backups.

Use test secrets only. Do not infer production cryptographic, browser, or remote synchronization qualification from local CRUD tests.

## Local User identity API

`openUserIdentity` creates or unlocks one password-protected RSA-OAEP identity per User subject. The API uses a separate local SQL database and refuses invalid identity records before decryption. `changeUserIdentityPassword` changes only the encrypted private-key envelope. The application creates or adopts the identity when a User unlocks a vault or accepts a shared vault, and it uses that identity to unwrap the protected vault key.

## Signed-in Storage synchronization

After sign-in, Password Manager gives each local vault database and each local User identity database its own `@ofsdk/sdk` Storage attachment and sync status. The SDK uses the verified User/Application Storage session to upload local encrypted history, restore remote history, or merge independent histories. The SDK runs SQL exchange in the background. Choosing a direct Room still stops Storage sync for the profile; simultaneous Room and Storage sync for different vault databases is not implemented. Local-only vault use and encrypted-file backup restoration remain available. The application does not configure Devices, Management, Selection, or Resource placement.

The desktop sidebar and Settings show live sync status. The app configures one SDK-wide sync status callback and owns status display and notice policy. The vault selector has no manual connect, restore, merge, attach, or sync controls. Signing out stops exchange without deleting local vaults. If credential cleanup fails, retry sign-out without clearing browser data. Guarded first-upload, restore, merge, revision, and publication checks remain active; the application automates the workflow, not the safety checks.

At startup, an owned vault attaches by creation key, using its local database name. A shared vault attaches by the owner's Storage Resource ID, which the application records locally when the member joins. The SDK does not probe retired creation keys or migrate Resources. Device Selection remains part of native Device-to-Device replication, not Password Manager browser sync.

Automated real-backend Chromium acceptance starts a fresh local unified owner composition with one User and the Password Manager Application. It verifies encrypted first upload, changed remote ciphertext after edits, clean-profile restore, offline edit/deletion merge, no Device Selection request, and sign-out with no further app token exchanges or remote change. It reads SQL rows through authorized Storage operations and checks isolated server persistence for raw test secrets and the master password. This qualifies only that local Chromium workflow. A successful attach alone is not proof of synchronization. It does not qualify production password-manager behavior, other browser engines, continuous remote delivery, durable replay, or native two-Device convergence.

## Shared vaults

A vault owner invites another User by their sign-in subject with a read-only or read-write role, from that vault's Settings page. The invite carries no secret that a chat message can leak. The member signs in, and the application lists every grant addressed to their subject with its role and state. The member accepts with their own master password: the application creates that User's identity when none exists on the device, or adopts the synced one, and submits its public key into a pending grant. When the owner has wrapped the vault key to that public key, the member's application decrypts it with their own identity, writes the protected key row into a new local vault database, claims the grant, attaches that database to the shared Resource by Resource ID, and unlocks the vault. The shared vault then appears in the member's selector. The owner's password is never used. First synchronization can fail if the join creates a local vault metadata row that conflicts with the owner's history; do not rely on the member's copy having the owner's items until synchronization succeeds.

A read-only member's write is denied by the server, and the application shows that denial instead of losing the edit. A member's password change re-wraps only their own identity key, so the vault data, the owner's access, and the other members are untouched. A revoked member's later exchange is denied, and their local copy stays usable offline, which matches the documented no-erasure policy.

## Vault format and development data

Every vault lives in its own local SQL database. The owner's first vault keeps the database name and Storage creation key `password-manager`; each other vault uses `password-manager-vault-<vault ID>`, which is also its creation key. Local names are a local choice, so the same vault can carry a different local name on another device.

The User identity record lives in a separate database. It stores the RSA-OAEP public key and a private key encrypted with AES-256-GCM. The master password and the identity record's salt and iteration count derive that wrapping key with PBKDF2-SHA-512.

Each vault has one random 256-bit vault key. Secrets, folders, and lock settings use AES-256-GCM with a fresh nonce per record. Each protected vault key row holds the vault key and its vault context encrypted to one User's public key. The row does not store the User subject. Unlock derives the wrapping key from the password, decrypts the identity private key, then uses that private key to recover the vault key from a protected row. An encrypted backup contains the exporting User's identity record, protected vault key, and vault data.

The app accepts only the current vault database schema. It does not migrate retired formats. Unsupported vault data and backups are refused without changes. Keep the original vault or backup and use the app version that created it.

To reset the development fixture, sign out, lock the vault, and close every other Password Manager tab for this origin. Then run this in the current app tab's browser console. The reset lists and removes every local vault database, its SQL sync journal, and its merge-candidate databases. It stops without deleting anything if pending sync recovery exists. Resolve that recovery before you retry. Type the confirmation phrase to continue. Reload the app after the reset.

```js
const databasePrefix = "password-manager";
const suffix = (name) => name.slice("ofdb:sql:".length);
const storedNames = (await indexedDB.databases())
  .map(({ name }) => name)
  .filter((name) => typeof name === "string");
const vaultNames = storedNames
  .filter((name) => name.startsWith("ofdb:sql:"))
  .map(suffix)
  .filter(
    (name) => name === databasePrefix || name.startsWith(`${databasePrefix}-vault-`)
  );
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

This reset leaves the local User identity databases and Room settings intact. It does not delete remote Storage Resources. Use a fresh browser profile to test setup from scratch.

## Device settings

Open **Settings → Devices**, or **Device settings** from the vault selector. No account or unlocked vault is required. Use the same Password Manager HTTPS origin on both devices, and use a different browser profile or browser for the second Device. Tabs in one browser profile share one Device identity and cannot pair with each other.

- Under **Your room**, choose **Create a new room**. This creates a private 12-word sync code, saves it on this device, turns direct sync on for this browser profile, and shows the Room name. Direct device sync is never disabled: you can create or join a Room while you are signed in to a Sync Server. In that case the page says that the Room replaces server sync for this profile. Give the code to your other device: read the words out, or create an invitation and let the other device scan the QR code or open the link. The code never reaches the signaling service, which sees only the Room ID. Name the Room so you can see which chain you are in at a glance. Direct device sync is never disabled: you can create or join a Room while you are signed in to a Sync Server. In that case the page says that the Room replaces server sync for this profile. Give the code to your other device: read the words out, or create an invitation and let the other device scan the QR code or open the link. The code never reaches the signaling service, which sees only the Room ID.
- On the other device, choose **I have a sync code**, enter the same 12 words, and choose **Join this room**. Scanning an invitation link adopts the same code without typing it. Only the device that created the invitation compares the fingerprint and approves the new device. Invitations expire after five minutes; create a new one after a disconnect.
- Sync status is a small icon with a short title. The sidebar and Settings show the same icon status; the vault selector has no manual connect, restore, merge, attach, or sync controls.
- To approve a device on this browser only, open **Add a device with its key**, paste its public key, review the fingerprint, and confirm. Labels and approvals stay local. You can remove an offline device. If a removal cannot be saved, the current tab blocks that key and asks you to retry. Reopen other tabs to pick up saved changes.
- The device list shows a fingerprint per approved device with its Room presence and connection state. Presence is an unverified hint, not a connection or an approval. Approved devices exchange encrypted vault history on their own; there is no sync button.
- Save the same trusted **Signaling URL** at the top of **Devices** on both devices before you set up sync. The suggested URL points to the Unified server. You can also use your own [signaling service](../../services/signaling-server/README.md). If it requires credentials, save them in the URL as `wss://username:password@signal.example.com/v1/ws`; the URL and credentials stay in this browser profile's local settings.

The application SDK peer store keeps a nonextractable Ed25519 device identity in origin-local IndexedDB, and each application keeps its sync code words locally. This does not protect either from compromised same-origin code. Clearing browser site data removes the device identity, approvals, and sync code. Pairing does not create a vault, add an Installation Device, or attach a store.

### Direct vault sync

On both devices, use the same sync code and approve the other device. **Create a new room** or **I have a sync code** binds the local vault database to that Room at the same time. Room selection and device approval alone do not share vault data. This choice applies to all encrypted vault history in this profile. It persists after restart. To move this profile to a different Room, use **Start a new sync chain**, which leaves the current Room and its approved devices. A signed-in profile can choose a Room: the page says that server sync for this profile stops and the Room takes over its data. Sign-in to Storage does not start while a Room is bound. A signed-in profile can choose a Room: the page says that server sync for this profile stops and the Room takes over its data. Sign-in to Storage does not start while a Room is bound. A retained database without known local provenance can still use Storage, but cannot bind to a direct Room. To use direct sync instead, export an encrypted backup and import it in a new browser profile.

Sync is automatic. Both devices keep Password Manager open; a vault can stay locked. Each approved device connects on its own while both share the Room, and each reconnect or new Room presence wakes the exchange again. To restore on a clean profile, approve both devices and use the same sync code on both before you create a vault. Open the restored vault from the selector with its existing master password. Offline edits merge after both devices come back online.

## Local development

Use the toolchain versions in `rust-toolchain.toml`, `.nvmrc`, and the root contributor guide. From the repository root:

```bash
pnpm install --frozen-lockfile --ignore-scripts
pnpm frontend:prepare
pnpm apps:dev
```

`pnpm frontend:prepare` builds local SQL/filesystem WASM and generated workspace dependencies. No sibling `ofdb` checkout is used.

Local vault use needs no service configuration. Use the [default Node setup](../../README.md#local-backend) to enable sign-in. Sign-in uses the ready Installation from the Node at `PUBLIC_UNIFIED_ORIGIN`. Set an origin only, with an optional port and no path. The local default is `https://unified.localhost:1355`; Portless also matches the worktree name and proxy port. A deployed example is `https://node.example.com:3444`. If setup is incomplete, the sign-in page links to `PUBLIC_NODE_SETUP_URL` (default: `https://management.localhost:1355/setup`; Portless supplies the matching app URL). The Node must publish the selected IdP and Storage bases and permit the Password Manager origin to read its status. The selected Installation must permit that origin to use IdP and Storage APIs and provide the existing sign-in and consent UI. Unified Create configures access for the Password Manager origin. After Join, the existing Installation must permit that origin.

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
pnpm --filter @ofsdk/password-manager test:share
```

Offline checks use a production build and a real service worker. They do not replace remote synchronization qualification. Run `test:sync` with the Portless proxy running on the configured port and Playwright Chromium installed; it builds `unified-server`, starts a fresh owner composition, and exercises the public Management and Password Manager workflows. This acceptance covers Chromium only. Record failures and qualification limits in CI results rather than claiming success from unit tests.

`test:share` starts its own fresh composition with two Users: the vault owner and the invited member. It drives the whole share workflow through the public application surface: the owner invites by User subject, the member submits its public key and accepts with only its own password, both Users' edits converge, a read-only member's write is refused, a revoked member's later exchange is denied while its local copy still unlocks, and the server stores encrypted key rows without the test secrets or passwords in plaintext. It runs only against the local composition in Chromium. It is not a claim of continuous delivery or wider offline convergence.
