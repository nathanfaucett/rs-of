# Vault data

## Vault format and development data

Every vault lives in its own local SQL database. The first unlinked local vault uses `password-manager.vault`. New account vaults and other local vaults use `password-manager.vault.<vault ID>`. Linking preserves the local database and uses its name as the Storage creation key. Local names are a local choice, so the same vault can carry a different local name on another device.

The User identity record lives in a separate database, `password-manager.identity.<hash>`. Vault bindings, lock settings, and the extension sign-in are in the `password-manager.local` KV database. The device identity, approvals, and Room are in `password-manager.peer`. It stores the RSA-OAEP public key and a private key encrypted with AES-256-GCM. The master password and the identity record's salt and iteration count derive that wrapping key with PBKDF2-SHA-512.

Each vault has one random 256-bit vault key. Secrets and folders use AES-256-GCM with a fresh nonce per record. Lock settings are local to each unlock identity on this device and are not part of vault history. Each protected vault key row holds the vault key and its vault context encrypted to one User's public key. The row does not store the User subject. Unlock derives the wrapping key from the password, decrypts the identity private key, then uses that private key to recover the vault key from a protected row.

The app accepts only the current vault database schema. It does not migrate retired formats. The app refuses unsupported vault data without changes. Keep the original vault and use the app version that created it.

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

This reset leaves the local User identity databases, local settings, and Room intact. It does not delete remote Storage Resources. Use a fresh browser profile to test setup from scratch.
