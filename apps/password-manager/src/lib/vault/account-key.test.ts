// @vitest-environment playwright

import { Transaction } from "@ofsdk/sql";
import { afterEach, expect, it, vi } from "vitest";
import { clearStorage, secureNote } from "../../test/utils";
import { decryptLockSettings, encryptLockSettings } from "./lock";
import { decrypt, deriveKey, encrypt, fromBase64, unwrapAccountKey } from "./storage/crypto";
import { openSharedDatabase } from "./storage/shared-database";
import { dbParam, parseText, validateVaultDatabase } from "./storage/vault-format";
import { createVault, unlockVault } from "./vault";

afterEach(async () => {
  await clearStorage();
});

it("persists and unlocks a versioned account key envelope", async () => {
  const password = "account-key-test-password";
  const vault = await createVault(password, "Account key test");
  const id = vault.id;
  await vault.close();

  const database = await openSharedDatabase();
  const client = database.client();
  let authentication: string;
  let salt: string;
  try {
    const [row] = await client.execute(
      "SELECT salt, authentication FROM vaults WHERE id = ?",
      (result) => ({
        salt: parseText(result, "salt"),
        authentication: parseText(result, "authentication"),
      }),
      [dbParam(id)]
    );
    if (!row) throw new Error("Missing created vault");
    salt = row.salt;
    authentication = row.authentication;
    await expect(validateVaultDatabase(database)).resolves.toBeUndefined();
  } finally {
    client.close();
    database.close();
  }

  const { accountKeyEnvelope } = JSON.parse(authentication);
  expect(accountKeyEnvelope).toMatchObject({
    version: 1,
    kdf: {
      algorithm: "PBKDF2-SHA-512",
      iterations: 600_000,
      salt,
    },
    wrappedAccountKey: {
      ciphertext: expect.any(String),
      nonce: expect.any(String),
    },
  });
  expect(atob(accountKeyEnvelope.kdf.salt)).toHaveLength(16);
  expect(atob(accountKeyEnvelope.wrappedAccountKey.ciphertext)).toHaveLength(48);
  expect(atob(accountKeyEnvelope.wrappedAccountKey.nonce)).toHaveLength(12);
  expect(accountKeyEnvelope.asymmetricKeys).toMatchObject({
    publicKey: expect.any(String),
    encryptedPrivateKey: {
      ciphertext: expect.any(String),
      nonce: expect.any(String),
    },
  });
  expect(atob(accountKeyEnvelope.asymmetricKeys.publicKey).length).toBeGreaterThanOrEqual(294);
  expect(
    atob(accountKeyEnvelope.asymmetricKeys.encryptedPrivateKey.ciphertext).length
  ).toBeGreaterThan(16);
  expect(atob(accountKeyEnvelope.asymmetricKeys.encryptedPrivateKey.nonce)).toHaveLength(12);

  const reopened = await unlockVault(password, id);
  try {
    expect(reopened.id).toBe(id);
    expect(reopened.name).toBe("Account key test");
  } finally {
    await reopened.close();
  }
}, 30000);

it("keeps persisted state unchanged when a new account envelope gets a wrong password", async () => {
  const password = "account-key-test-password";
  const vault = await createVault(password, "Wrong password test");
  const id = vault.id;
  await vault.encryptAndStore(secureNote("Retained record"));
  await vault.close();

  async function snapshot() {
    const database = await openSharedDatabase();
    const client = database.client();
    try {
      return {
        vaults: await client.executeRaw("SELECT * FROM vaults ORDER BY id"),
        secrets: await client.executeRaw("SELECT * FROM secrets ORDER BY id"),
        folders: await client.executeRaw("SELECT * FROM folders ORDER BY id"),
        lockSettings: await client.executeRaw("SELECT * FROM lock_settings ORDER BY vault_id"),
        revision: Array.from(await database.historyRevision()),
      };
    } finally {
      client.close();
      database.close();
    }
  }

  const before = await snapshot();
  await expect(unlockVault("wrong-account-key-password", id)).rejects.toThrow("Wrong password");
  expect(await snapshot()).toEqual(before);
}, 30000);

it("atomically migrates legacy v2 records to the account key after correct unlock", async () => {
  const password = "legacy-v2-password";
  const vault = await createVault(password, "Legacy v2 test");
  const id = vault.id;
  const secret = secureNote("Legacy record");
  const item = await vault.encryptAndStore(secret);
  const folder = await vault.createFolder("Legacy folder");
  await vault.saveLockSettings({ timeoutMinutes: 15 });
  await vault.close();

  const database = await openSharedDatabase();
  const client = database.client();
  try {
    const [metadata] = await client.execute(
      "SELECT salt, authentication FROM vaults WHERE id = ?",
      (row) => ({ salt: parseText(row, "salt"), authentication: parseText(row, "authentication") }),
      [dbParam(id)]
    );
    if (!metadata) throw new Error("Missing legacy fixture vault");
    const wrappingKey = await deriveKey(password, fromBase64(metadata.salt));
    const authentication = JSON.parse(metadata.authentication) as Record<string, unknown>;
    const legacyAuthentication = Object.fromEntries(
      Object.entries(authentication).filter(([field]) => field !== "accountKeyEnvelope")
    );
    await client.executeRaw("UPDATE vaults SET authentication = ? WHERE id = ?", [
      dbParam(JSON.stringify(legacyAuthentication)),
      dbParam(id),
    ]);
    for (const [table, record] of [
      ["secrets", JSON.parse(secret)],
      ["folders", folder],
    ] as const) {
      const encrypted = await encrypt(wrappingKey, JSON.stringify(record));
      await client.executeRaw(
        `UPDATE ${table} SET ciphertext = ?, nonce = ? WHERE id = ? AND vault_id = ?`,
        [dbParam(encrypted.ciphertext), dbParam(encrypted.nonce), dbParam(record.id), dbParam(id)]
      );
    }
    const encryptedSettings = JSON.parse(
      await encryptLockSettings(wrappingKey, id, { timeoutMinutes: 15 })
    );
    await client.executeRaw(
      "UPDATE lock_settings SET ciphertext = ?, nonce = ? WHERE vault_id = ?",
      [dbParam(encryptedSettings.ciphertext), dbParam(encryptedSettings.nonce), dbParam(id)]
    );
  } finally {
    client.close();
    database.close();
  }

  async function persistedState() {
    const opened = await openSharedDatabase();
    const reader = opened.client();
    try {
      return {
        vaults: await reader.executeRaw("SELECT * FROM vaults ORDER BY id"),
        secrets: await reader.executeRaw("SELECT * FROM secrets ORDER BY id"),
        folders: await reader.executeRaw("SELECT * FROM folders ORDER BY id"),
        lockSettings: await reader.executeRaw("SELECT * FROM lock_settings ORDER BY vault_id"),
        revision: Array.from(await opened.historyRevision()),
      };
    } finally {
      reader.close();
      opened.close();
    }
  }

  const before = await persistedState();
  await expect(unlockVault("wrong-legacy-password", id)).rejects.toThrow("Wrong password");
  expect(await persistedState()).toEqual(before);

  type ExecuteRawParams = Parameters<Transaction["executeRaw"]>[1];
  const original = Transaction.prototype.executeRaw;
  const failedMigration = vi
    .spyOn(Transaction.prototype, "executeRaw")
    .mockImplementation(async function (
      this: Transaction,
      sql: string,
      ...args: [params?: ExecuteRawParams]
    ) {
      if (sql.includes("UPDATE folders")) {
        throw new DOMException("Storage denied", "QuotaExceededError");
      }
      return original.call(this, sql, ...args);
    });
  await expect(unlockVault(password, id)).rejects.toThrow();
  failedMigration.mockRestore();
  expect(await persistedState()).toEqual(before);

  const reopened = await unlockVault(password, id);
  try {
    expect((await reopened.loadSecrets())[0]?.name).toBe("Legacy record");
    expect(await reopened.loadFolders()).toEqual([folder]);
    expect(await reopened.loadLockSettings()).toEqual({ timeoutMinutes: 15 });

    const opened = await openSharedDatabase();
    const reader = opened.client();
    try {
      const [metadata] = await reader.execute(
        "SELECT salt, authentication FROM vaults WHERE id = ?",
        (row) => ({
          salt: parseText(row, "salt"),
          authentication: parseText(row, "authentication"),
        }),
        [dbParam(id)]
      );
      if (!metadata) throw new Error("Missing migrated vault");
      const wrappingKey = await deriveKey(password, fromBase64(metadata.salt));
      const envelope = JSON.parse(metadata.authentication).accountKeyEnvelope;
      expect(envelope).toBeDefined();
      const accountKey = await unwrapAccountKey(wrappingKey, envelope);
      const secrets = await reader.execute(
        "SELECT ciphertext, nonce FROM secrets WHERE vault_id = ?",
        (row) => ({ ciphertext: parseText(row, "ciphertext"), nonce: parseText(row, "nonce") }),
        [dbParam(id)]
      );
      const folders = await reader.execute(
        "SELECT ciphertext, nonce FROM folders WHERE vault_id = ?",
        (row) => ({ ciphertext: parseText(row, "ciphertext"), nonce: parseText(row, "nonce") }),
        [dbParam(id)]
      );
      const settings = await reader.execute(
        "SELECT ciphertext, nonce FROM lock_settings WHERE vault_id = ?",
        (row) => ({ ciphertext: parseText(row, "ciphertext"), nonce: parseText(row, "nonce") }),
        [dbParam(id)]
      );
      const secretRow = secrets[0];
      const folderRow = folders[0];
      const settingsRow = settings[0];
      if (!secretRow || !folderRow || !settingsRow) {
        throw new Error("Missing migrated encrypted records.");
      }
      expect(JSON.parse(await decrypt(accountKey, secretRow.ciphertext, secretRow.nonce))).toEqual(
        item
      );
      expect(JSON.parse(await decrypt(accountKey, folderRow.ciphertext, folderRow.nonce))).toEqual(
        folder
      );
      expect(await decryptLockSettings(accountKey, id, JSON.stringify(settingsRow))).toEqual({
        timeoutMinutes: 15,
      });
      const nonces = [secretRow.nonce, folderRow.nonce, settingsRow.nonce];
      expect(nonces.map((nonce) => fromBase64(nonce).byteLength)).toEqual([12, 12, 12]);
      expect(new Set(nonces).size).toBe(nonces.length);
      await expect(decrypt(wrappingKey, secretRow.ciphertext, secretRow.nonce)).rejects.toThrow();
      await expect(decrypt(wrappingKey, folderRow.ciphertext, folderRow.nonce)).rejects.toThrow();
      await expect(
        decryptLockSettings(wrappingKey, id, JSON.stringify(settingsRow))
      ).rejects.toThrow();

      const addedSecret = await reopened.encryptAndStore(secureNote("Account-key write"));
      const addedFolder = await reopened.createFolder("Account-key folder");
      await reopened.saveLockSettings({ timeoutMinutes: 30 });
      const [writtenSecret] = await reader.execute(
        "SELECT ciphertext, nonce FROM secrets WHERE id = ?",
        (row) => ({ ciphertext: parseText(row, "ciphertext"), nonce: parseText(row, "nonce") }),
        [dbParam(addedSecret.id)]
      );
      const [writtenFolder] = await reader.execute(
        "SELECT ciphertext, nonce FROM folders WHERE id = ?",
        (row) => ({ ciphertext: parseText(row, "ciphertext"), nonce: parseText(row, "nonce") }),
        [dbParam(addedFolder.id)]
      );
      const [writtenSettings] = await reader.execute(
        "SELECT ciphertext, nonce FROM lock_settings WHERE vault_id = ?",
        (row) => ({ ciphertext: parseText(row, "ciphertext"), nonce: parseText(row, "nonce") }),
        [dbParam(id)]
      );
      if (!writtenSecret || !writtenFolder || !writtenSettings) {
        throw new Error("Missing account-key encrypted records.");
      }
      expect(
        JSON.parse(await decrypt(accountKey, writtenSecret.ciphertext, writtenSecret.nonce))
      ).toMatchObject({ id: addedSecret.id, name: addedSecret.name });
      expect(
        JSON.parse(await decrypt(accountKey, writtenFolder.ciphertext, writtenFolder.nonce))
      ).toEqual(addedFolder);
      expect(await decryptLockSettings(accountKey, id, JSON.stringify(writtenSettings))).toEqual({
        timeoutMinutes: 30,
      });
      await expect(
        decrypt(wrappingKey, writtenSecret.ciphertext, writtenSecret.nonce)
      ).rejects.toThrow();
      await expect(
        decrypt(wrappingKey, writtenFolder.ciphertext, writtenFolder.nonce)
      ).rejects.toThrow();
      await expect(
        decryptLockSettings(wrappingKey, id, JSON.stringify(writtenSettings))
      ).rejects.toThrow();
    } finally {
      reader.close();
      opened.close();
    }
  } finally {
    await reopened.close();
  }
}, 30000);

it("leaves legacy rows unchanged when their decrypted secret is invalid", async () => {
  const password = "invalid-legacy-snapshot-password";
  const vault = await createVault(password, "Invalid legacy snapshot");
  const id = vault.id;
  const plaintext = secureNote("Legacy record");
  await vault.encryptAndStore(plaintext);
  await vault.close();
  const secret = JSON.parse(plaintext) as Record<string, unknown> & { name?: unknown };
  secret.name = "";

  const database = await openSharedDatabase();
  const client = database.client();
  try {
    const [metadata] = await client.execute(
      "SELECT salt, authentication FROM vaults WHERE id = ?",
      (row) => ({ salt: parseText(row, "salt"), authentication: parseText(row, "authentication") }),
      [dbParam(id)]
    );
    if (!metadata) throw new Error("Missing invalid legacy fixture vault");
    const wrappingKey = await deriveKey(password, fromBase64(metadata.salt));
    const authentication = JSON.parse(metadata.authentication) as Record<string, unknown> & {
      accountKeyEnvelope?: unknown;
    };
    authentication.accountKeyEnvelope = undefined;
    const encrypted = await encrypt(wrappingKey, JSON.stringify(secret));
    await client.executeRaw("UPDATE vaults SET authentication = ? WHERE id = ?", [
      dbParam(JSON.stringify(authentication)),
      dbParam(id),
    ]);
    await client.executeRaw("UPDATE secrets SET ciphertext = ?, nonce = ? WHERE vault_id = ?", [
      dbParam(encrypted.ciphertext),
      dbParam(encrypted.nonce),
      dbParam(id),
    ]);
  } finally {
    client.close();
    database.close();
  }

  async function persistedState() {
    const opened = await openSharedDatabase();
    const reader = opened.client();
    try {
      return {
        vaults: await reader.executeRaw("SELECT * FROM vaults ORDER BY id"),
        secrets: await reader.executeRaw("SELECT * FROM secrets ORDER BY id"),
        folders: await reader.executeRaw("SELECT * FROM folders ORDER BY id"),
        lockSettings: await reader.executeRaw("SELECT * FROM lock_settings ORDER BY vault_id"),
        revision: Array.from(await opened.historyRevision()),
      };
    } finally {
      reader.close();
      opened.close();
    }
  }

  const before = await persistedState();
  await expect(unlockVault(password, id)).rejects.toThrow();
  expect(await persistedState()).toEqual(before);
}, 30000);

it("migrates transitional ciphertext when an earlier unlock already stored an account envelope", async () => {
  const password = "transitional-v2-password";
  const vault = await createVault(password, "Transitional v2 test");
  const id = vault.id;
  const secret = secureNote("Transitional record");
  const expected = await vault.encryptAndStore(secret);
  await vault.close();

  const database = await openSharedDatabase();
  const client = database.client();
  try {
    const [metadata] = await client.execute(
      "SELECT salt FROM vaults WHERE id = ?",
      (row) => parseText(row, "salt"),
      [dbParam(id)]
    );
    if (!metadata) throw new Error("Missing transitional fixture vault");
    const wrappingKey = await deriveKey(password, fromBase64(metadata));
    const legacyCiphertext = await encrypt(wrappingKey, JSON.stringify(expected));
    await client.executeRaw("UPDATE secrets SET ciphertext = ?, nonce = ? WHERE id = ?", [
      dbParam(legacyCiphertext.ciphertext),
      dbParam(legacyCiphertext.nonce),
      dbParam(expected.id),
    ]);
  } finally {
    client.close();
    database.close();
  }

  const reopened = await unlockVault(password, id);
  try {
    expect(await reopened.loadSecrets()).toEqual([expected]);
  } finally {
    await reopened.close();
  }
}, 30000);

it("adds an asymmetric key pair when unlocking an envelope that does not have one", async () => {
  const password = "account-key-upgrade-password";
  const vault = await createVault(password, "Missing asymmetric key test");
  const id = vault.id;
  await vault.close();

  const database = await openSharedDatabase();
  const client = database.client();
  try {
    const [value] = await client.execute(
      "SELECT authentication FROM vaults WHERE id = ?",
      (row) => parseText(row, "authentication"),
      [dbParam(id)]
    );
    if (!value) throw new Error("Missing created vault");
    const authentication = JSON.parse(value);
    authentication.accountKeyEnvelope.asymmetricKeys = undefined;
    await client.executeRaw("UPDATE vaults SET authentication = ? WHERE id = ?", [
      dbParam(JSON.stringify(authentication)),
      dbParam(id),
    ]);
  } finally {
    client.close();
    database.close();
  }

  const reopened = await unlockVault(password, id);
  try {
    const encodedPublicKey = reopened.publicKey;
    if (!encodedPublicKey) throw new Error("Expected the generated account public key");
    const publicKey = await crypto.subtle.importKey(
      "spki",
      fromBase64(encodedPublicKey),
      { name: "RSA-OAEP", hash: "SHA-256" },
      false,
      ["encrypt"]
    );
    const ciphertext = await crypto.subtle.encrypt(
      { name: "RSA-OAEP" },
      publicKey,
      new TextEncoder().encode("upgraded account private key")
    );
    const decrypted = await reopened.decryptWithPrivateKey(ciphertext);
    expect(new TextDecoder().decode(decrypted)).toBe("upgraded account private key");
  } finally {
    await reopened.close();
  }

  const updatedDatabase = await openSharedDatabase();
  const updatedClient = updatedDatabase.client();
  try {
    const [value] = await updatedClient.execute(
      "SELECT authentication FROM vaults WHERE id = ?",
      (row) => parseText(row, "authentication"),
      [dbParam(id)]
    );
    if (!value) throw new Error("Missing upgraded vault");
    expect(JSON.parse(value).accountKeyEnvelope.asymmetricKeys).toBeDefined();
  } finally {
    updatedClient.close();
    updatedDatabase.close();
  }
}, 30000);

it("rejects unknown asymmetric key envelope fields when opening the database", async () => {
  const vault = await createVault("account-key-test-password", "Strict envelope test");
  const id = vault.id;
  await vault.close();

  const database = await openSharedDatabase();
  const client = database.client();
  try {
    const [value] = await client.execute(
      "SELECT authentication FROM vaults WHERE id = ?",
      (row) => parseText(row, "authentication"),
      [dbParam(id)]
    );
    if (!value) throw new Error("Missing created vault");
    const authentication = JSON.parse(value);
    authentication.accountKeyEnvelope.asymmetricKeys.extra = true;
    await client.executeRaw("UPDATE vaults SET authentication = ? WHERE id = ?", [
      dbParam(JSON.stringify(authentication)),
      dbParam(id),
    ]);
  } finally {
    client.close();
    database.close();
  }

  await expect(async () => {
    const opened = await openSharedDatabase();
    opened.close();
  }).rejects.toThrow("SQL row parser failed");
}, 30000);

it("rejects a tampered wrapped key when unlocking", async () => {
  const password = "account-key-test-password";
  const vault = await createVault(password, "Tampered key test");
  const id = vault.id;
  await vault.close();

  const database = await openSharedDatabase();
  const client = database.client();
  try {
    const [value] = await client.execute(
      "SELECT authentication FROM vaults WHERE id = ?",
      (row) => parseText(row, "authentication"),
      [dbParam(id)]
    );
    if (!value) throw new Error("Missing created vault");
    const authentication = JSON.parse(value);
    const ciphertext = authentication.accountKeyEnvelope.wrappedAccountKey.ciphertext as string;
    authentication.accountKeyEnvelope.wrappedAccountKey.ciphertext = `${ciphertext[0] === "A" ? "B" : "A"}${ciphertext.slice(1)}`;
    await client.executeRaw("UPDATE vaults SET authentication = ? WHERE id = ?", [
      dbParam(JSON.stringify(authentication)),
      dbParam(id),
    ]);
  } finally {
    client.close();
    database.close();
  }

  await expect(unlockVault(password, id)).rejects.toThrow(
    "Wrong password or damaged vault account key envelope"
  );
}, 30000);

it("rejects an invalid account envelope when opening the database", async () => {
  const vault = await createVault("account-key-test-password", "Invalid envelope test");
  const id = vault.id;
  await vault.close();

  const database = await openSharedDatabase();
  const client = database.client();
  try {
    const [value] = await client.execute(
      "SELECT authentication FROM vaults WHERE id = ?",
      (row) => parseText(row, "authentication"),
      [dbParam(id)]
    );
    if (!value) throw new Error("Missing created vault");
    const authentication = JSON.parse(value);
    authentication.accountKeyEnvelope.version = 2;
    await client.executeRaw("UPDATE vaults SET authentication = ? WHERE id = ?", [
      dbParam(JSON.stringify(authentication)),
      dbParam(id),
    ]);
  } finally {
    client.close();
    database.close();
  }

  await expect(async () => {
    const opened = await openSharedDatabase();
    opened.close();
  }).rejects.toThrow();
}, 30000);
