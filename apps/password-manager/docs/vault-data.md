# Vault data

## Vault format and development data

Every vault lives in its own local SQL database. The first unlinked local vault uses `password-manager.vault`. New account vaults and other local vaults use `password-manager.vault.<vault ID>`. Linking preserves the local database and uses its name as the Storage creation key. Local names are a local choice, so the same vault can carry a different local name on another device.

The User identity record lives in a separate database, `password-manager.identity.<hash>`. Vault bindings, lock settings, and the extension sign-in are in the `password-manager.local` KV database. The device identity, approvals, and Room are in `password-manager.peer`. It stores the RSA-OAEP public key and a private key encrypted with AES-256-GCM. The master password and the identity record's salt and iteration count derive that wrapping key with PBKDF2-SHA-512.

## SQL primary keys

Protected vault key rows use a database-generated `UUID PRIMARY KEY` and the [SQL UUID primary-key optimization](../../../packages/sql/README.md#public-interface). Their row IDs are not needed before insert.

Vault, secret, and folder IDs remain app-assigned UUID strings stored as `TEXT PRIMARY KEY`. The app needs the vault ID before opening a named vault database. It also needs secret and folder IDs before encrypting and upserting those records. `user_identity.subject` holds an account subject or a local marker, not necessarily a UUID. Each text primary key uses a unique index and a separate internal UUIDv7. Changing only the column type would break inserts because the engine rejects supplied IDs for single-column UUID primary keys.

## Vault encryption and schema setup

Each vault has one random 256-bit vault key. Secrets and folders use AES-256-GCM with a fresh nonce per record. Lock settings are local to each unlock identity on this device and are not part of vault history. Each protected vault key row holds the vault key and its vault context encrypted to one User's public key. The row does not store the User subject. Unlock derives the wrapping key from the password, decrypts the identity private key, then uses that private key to recover the vault key from a protected row.

Numbered SQL files create both databases: `src/lib/vault/storage/migrations` for a vault and `src/lib/user-identity-migrations` for a User identity. The app runs them with the [SQL migration runner](../../../packages/sql/README.md#explicit-application-migrations). An unused database stays empty until the first write or restore, because only an empty database can receive a restore. The first write commits the schema and the first record in one transaction. When the app opens any other database, it runs the pending files.

The app refuses a database whose migration history does not match its files, and a database with app tables but no migration history. It does not change the refused data. Keep the original data and use the app version that created it. Sync runs the same check on each private replica copy. A merge also requires the same tables and columns in both copies.

Until the first release, each schema has one file, which changes in place. After such a change, reset the local development data and its Storage copies.

On a disposable browser profile, to reset the development fixture, sign out, lock the vault, and close every other Password Manager tab for this origin. Then run this in the current app tab's browser console. The reset lists and removes every local vault database, its SQL sync journal, and its merge-candidate databases. It stops without deleting anything if pending sync recovery exists. Resolve that recovery before you retry. Type the confirmation phrase to continue. Reload the app after the reset.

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

This reset leaves the local User identity databases, local settings, and Room intact. If the app refuses a User identity database, reset the site data or use a fresh browser profile instead. It does not delete remote Storage Resources. Use a fresh browser profile to test setup from scratch.
