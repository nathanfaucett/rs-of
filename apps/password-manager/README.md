# Password-manager reference application

This Svelte application demonstrates the platform's north-star workflow. It is intentionally small and is **not a qualified production password manager**.

## Current local behavior

- Vaults use the browser `@ofsdk/sql` package and IndexedDB.
- Core local vault operations do not require an IdP account or Storage service.
- Search and filters work together. Select an item name to view its details, move it to an existing folder, or choose **Edit**. Details appear beside the list on desktop and below it on narrow screens. Login details show password history. **Launch** opens a valid HTTP or HTTPS website in a new tab.
- The vault selector and the navigation sidebar for an unlocked local vault link to the OIDC sign-in route when you are signed out. On narrow screens, use **Open navigation** in the page header. **Close navigation** and Escape return focus to that button. If the window switches to the desktop layout while navigation is open, focus moves to the current desktop destination.
- Secrets, folders, and lock settings use AES-256-GCM with a fresh random 12-byte nonce per record and the in-memory Account Encryption Key. PBKDF2-SHA-512 with 600,000 iterations derives the key that unwraps the account key from the master password.
- The account key envelope stores a base64 SPKI RSA-OAEP public key (2048-bit minimum, SHA-256) and an AES-256-GCM-encrypted PKCS#8 private key. The imported private key stays in the unlocked handle and is cleared on close.
- Press Enter to create or unlock a vault. The create form shows the master-password rule before submission.
- Vault names stay encrypted and do not appear in the vault selector or Storage metadata. The unlocked navigation shows the decrypted name.
- Protected values start masked. Use **Show** to reveal one field. Changing a hidden custom field to another type clears its draft value; cancel the edit to keep the saved field. Copy feedback does not include the value. The application does not clear the clipboard automatically.
- A confirmed inactivity timeout save starts a new deadline for the unlocked vault. Unlock loads the saved setting from the encrypted vault. Returning to the vault selector with the browser Back button ends the unlocked session.
- Leaving a dirty item draft asks for confirmation. Locking does not ask: it clears the decrypted view and discards unsaved edits. A save already written to local storage can still be present after unlock.
- Browser local storage is not an encrypted backup. Keep a separate encrypted backup and verify recovery in a clean browser profile.
- To back up an unlocked vault, use **Download encrypted backup** in Settings. To import a current encrypted backup, use **Restore encrypted backup** in the selector and enter the password used to make it. Restore does not overwrite an existing vault.
- Items stay in Trash until you restore them or confirm permanent deletion. There is no automatic deletion. Permanent deletion does not change existing backups.

Use test secrets only. Do not infer production cryptographic, browser, or remote synchronization qualification from local CRUD tests.

## Automatic synchronization

After sign-in, the Password Manager sync coordinator attaches the persistent `password-manager` SQL Database to `@ofsdk/sdk` with the vault's existing history policy and validation. The SDK uses the verified User/Application Storage session to upload, restore, or merge encrypted vault history. It schedules background exchange even while the vault is locked. Local vault use and encrypted backup restore do not require a network or account. The application does not configure Devices, Management, Selection, or Resource placement.

The coordinator owns the status shown in the sidebar: local only, connecting, syncing, synced, or stopped on error. It owns one sync attachment. It ignores status and open results from an attachment request that is no longer current. A replacement login waits for the old worker to detach, its SQL handle to close, and the decrypted vault to lock before attaching. Vault lock alone closes only the decrypted vault handle. Sign-out locks the vault, clears the session, and waits for sync to detach before releasing its SQL handle. It does not delete local vaults. If cleanup fails, retry sign-out without clearing browser data.

The same coordinator owns signed-out direct sync and signed-in Storage sync. A normal Storage login retires the direct worker before attempting a Storage attachment. The two modes do not run in parallel. Direct denial or transport failure never starts Storage sign-in, and no catalog bridge maps a Chain Store to a Storage Resource.

Storage authorizes browser WebSocket sync in the current User/Application Resource namespace. The SDK uses the exact local Database name `password-manager` as the Storage creation key. It does not probe retired creation keys or migrate Resources. Device Selection remains part of native Device-to-Device replication, not Password Manager browser sync.

Automated real-backend Chromium acceptance starts a fresh local unified owner composition with one User and the Password Manager Application. It verifies encrypted first upload, changed remote ciphertext after edits, clean-profile restore, offline edit/deletion merge, no Device Selection request, and sign-out with no further app token exchanges or remote change. It reads SQL rows through authorized Storage operations and checks isolated server persistence for raw test secrets and the master password. This qualifies only that local Chromium workflow. A successful attach alone is not proof of synchronization. It does not qualify production password-manager behavior, other browser engines, continuous remote delivery, durable replay, or native two-Device convergence.

## Direct vault sync

Direct mode is off by default. In a web build with `chain-webrtc` and `VITE_DIRECT_VAULT_SYNC=1`, use **Direct vault sync** on the signed-out vault selector. Create an invitation, share it through a trusted channel, and import the other peer's invitation. Compare the Chain ID and peer public keys before approving. Each peer must approve locally. Approval shares encrypted history for all local vaults, not only the last vault you opened. Keep an independent encrypted backup.

Each local vault database can attach to one sync scope: one Chain or one Storage service and account (issuer, subject, and Application). Sign-out, revocation and reload do not clear this binding. A scope mismatch stops sync but leaves local vaults available. Use a separate browser profile for another scope. Databases with history from before scope binding are local-only because their sync origin cannot be verified.

The direct worker uses the vault record policy in both directions and validates private SQL stages before publication. It does not use generic SQL history exchange, Storage authorization, or vault unlock credentials. It can run with the vault locked while the page remains open. Endpoint identities and local approvals persist; a reload does not start a worker without explicit pairing consent. To reconnect after reload, re-import the peer invitation and approve. To revoke, use **Revoke peer and stop** in the selector. If the write fails, the worker stops but the approval may still exist. Select **Retry revocation** before closing the page. Earlier copies remain, and an IndexedDB commit already issued may finish. Neither peer is a permanent authority; Endpoint key order only selects the WebRTC offerer. After approval, local vault commits, browser wake or focus, and **Sync now** request another pass without checking presence. Requests received during an exchange combine into one follow-up pass. Applying incoming history does not request a pass. The answerer checks for an offer, and periodic polling still covers a peer that has not made one.

Each validated publication is guarded at one destination. The responder records its latest committed receipt for the peer and store in the same transaction as the history. If the result is uncertain, the next session checks the exact operation and builds a new candidate from fresh history. This is not a distributed transaction or a durable receipt archive.

For local qualification after `pnpm frontend:prepare`, build the optional transport and the app:

```sh
RUSTFLAGS='-C link-arg=-zstack-size=16777216' wasm-pack build db/wasm --target web --release --no-opt --out-dir ../../packages/sql/pkg --features sync,chain-webrtc --locked
pnpm --filter @ofsdk/sql run build:esm
VITE_DIRECT_VAULT_SYNC=1 pnpm --filter @ofsdk/password-manager run build
cargo build --locked -p of-chain-sdk --features native --bin chain-rendezvous
pnpm --filter @ofsdk/password-manager exec playwright test --config playwright.direct-sync.config.ts
```

The test starts only the static app preview and the rendezvous process. It uses two isolated Chromium contexts on Linux and covers locked restore, independent-history merge, offline edits and deletions, scope retention, scheduling without positive presence, and revocation retry. For a separate deployment, forward the same-origin `/chain-rendezvous/v1` and `/chain-rendezvous/webrtc/v1` paths to the rendezvous process. This app supplies no STUN or TURN configuration. Direct browser-to-browser ICE on the test host is qualified; cross-network reach, relays, other browsers, extensions, and background sync after page close are not qualified.

### Back up direct-sync trust to a Service Node

In a direct-sync-enabled web build, save your own invitation before signing in.
In the signed-in vault selector, open **Service Node ChainTrust backup**. Enter
that invitation and a separate long, random recovery phrase. Give consent and
select **Upload trust backup**. Keep the latest receipt outside the Service
Node and keep the recovery phrase separately. Neither the receipt nor the backup Resource
contains an Endpoint private key, vault data, or a decryption key.

To recover, use **Sign in for ChainTrust backup only** with the same User and Application on a browser profile without local trust for that Chain. This sign-in does not attach the local vault database to Storage. Select **Restore trust**, paste the receipt,
enter the phrase, and give consent. Restore authenticates the exact revision,
account, Chain, and previous Endpoint. It never overwrites or merges local
trust. Copy the new invitation before signing out. Each desired Peer must
approve the new key; revoke the old key separately. Restore does not start a
direct worker or recover vault contents.

The browser backup uses a new Storage Resource for each explicit upload. Keep
only the latest trusted receipt for recovery. An older receipt explicitly
selects older trust; the app cannot know a newer receipt existed. A Service
Node can withhold or delete the selected revision, but cannot substitute an
older revision for it. The browser receipt and payload are not interchangeable
with native ChainTrust backups. Existing browser trust and vault formats do not
change. Backup runs separately from both the direct worker and the regular
signed-in vault sync worker.

Local Chromium acceptance uses a real IdP, Storage service, and rendezvous server. It covers explicit consent, rejection of a missing revision or mismatched Endpoint, clean-profile restore and reload, and direct sync only after fresh peer approval. This is not recovery of vault data or of an Installation Device.

With the Portless proxy running and the SQL WASM build containing both `sync`
and `chain-webrtc`, run the real-Node Chromium workflow:

```sh
cargo build --locked -p unified-server
cargo build --locked -p of-chain-sdk --features native --bin chain-rendezvous
VITE_DIRECT_VAULT_SYNC=1 pnpm --filter @ofsdk/password-manager exec playwright test --config playwright.sync.config.ts
```

## Vault format and development data

The current app uses the local SQL Database name and Storage creation key `password-manager`. New secret, folder, and lock-setting records are encrypted with the Account Encryption Key, which the master-password-derived key wraps in the vault authentication record. That envelope also stores the RSA public key and the Account-Key-encrypted private key. The app accepts only this vault format. It does not migrate older authentication envelopes or ciphertext. Encrypted backups use format v5 and preserve the Account Encryption Key envelope; the importer accepts only this format. Unsupported vault data and backups are refused without changes. Keep the original vault or backup and use the app version that created it.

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

## Local development

Use the toolchain versions in `rust-toolchain.toml`, `.nvmrc`, and the root contributor guide. From the repository root:

```bash
pnpm install --frozen-lockfile --ignore-scripts
pnpm frontend:prepare
pnpm apps:dev
```

`pnpm frontend:prepare` builds local SQL/filesystem WASM and generated workspace dependencies. No sibling `ofdb` checkout is used.

Local vault use needs no service configuration. Use the [default Node setup](../../README.md#local-backend) to enable sign-in. Sign-in uses the ready Installation from the Node at `PUBLIC_UNIFIED_ORIGIN` (default: `https://unified.localhost:1355`; Portless also matches the worktree name and proxy port). If setup is incomplete, the sign-in page links to `PUBLIC_NODE_SETUP_URL` (default: `https://of.localhost:1355/setup`; Portless supplies the matching app URL). The Node must publish the selected IdP and Storage bases and permit the Password Manager origin to read its status. The selected Installation must permit that origin to use IdP and Storage APIs and provide the existing sign-in and consent UI. Unified Create configures access for the Password Manager origin. After Join, the existing Installation must permit that origin.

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

Use the public `@ofsdk/sql` browser facade and `@ofsdk/sdk`. The two sync modes share one coordinator and the same vault history policy and validation. Direct Endpoint identity does not replace OIDC for Storage.

## Checks

```bash
pnpm --filter @ofsdk/password-manager test
pnpm --filter @ofsdk/password-manager check
pnpm --filter @ofsdk/password-manager test:offline
pnpm --filter @ofsdk/password-manager test:extension
pnpm --filter @ofsdk/password-manager test:sync
```

Offline checks use a production build and a real service worker. They do not replace remote synchronization qualification. Run `test:sync` with the Portless proxy running on the configured port and Playwright Chromium installed; it builds `unified-server`, starts a fresh owner composition, and exercises the public Management and Password Manager workflows. This acceptance covers Chromium only. Record failures and qualification limits in CI results rather than claiming success from unit tests.
