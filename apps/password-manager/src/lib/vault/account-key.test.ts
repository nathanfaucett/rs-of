// @vitest-environment playwright

import { Database } from "@ofsdk/sql";
import { afterEach, expect, it } from "vitest";
import { clearStorage, secureNote } from "../../test/utils";
import {
  accountKeyAdditionalData,
  createAuthentication,
  deriveKey,
  encrypt,
  fromBase64,
  toBase64,
} from "./storage/crypto";
import { openSharedDatabase, SHARED_DB_NAME } from "./storage/shared-database";
import { dbParam, parseText, validateVaultDatabase } from "./storage/vault-format";
import { createVault, unlockVault } from "./vault";

afterEach(async () => {
  await clearStorage();
});

async function persistedState() {
  const database = await Database.open(SHARED_DB_NAME);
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
    version: 2,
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

it("refuses a vault without current account-key authentication without changing its data", async () => {
  const password = "legacy-auth-password";
  const vault = await createVault(password, "Unsupported vault");
  const id = vault.id;
  const plaintext = secureNote("Legacy encrypted record");
  const secret = await vault.encryptAndStore(plaintext);
  await vault.close();

  const database = await Database.open(SHARED_DB_NAME);
  const client = database.client();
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
    const proof = JSON.parse(row.authentication);
    proof.accountKeyEnvelope = undefined;
    const wrappingKey = await deriveKey(password, fromBase64(row.salt));
    const legacyCiphertext = await encrypt(wrappingKey, plaintext);
    await client.executeRaw("UPDATE vaults SET authentication = ? WHERE id = ?", [
      dbParam(JSON.stringify(proof)),
      dbParam(id),
    ]);
    await client.executeRaw("UPDATE secrets SET ciphertext = ?, nonce = ? WHERE id = ?", [
      dbParam(legacyCiphertext.ciphertext),
      dbParam(legacyCiphertext.nonce),
      dbParam(secret.id),
    ]);
  } finally {
    client.close();
    database.close();
  }

  const before = await persistedState();
  await expect(unlockVault(password, id)).rejects.toThrow(/unsupported.*vault format/i);
  expect(await persistedState()).toEqual(before);
});

it("refuses a legacy account-key envelope without changing its data", async () => {
  const password = "legacy-envelope-password";
  const vault = await createVault(password, "Legacy envelope");
  const id = vault.id;
  await vault.encryptAndStore(secureNote("Current encrypted record"));
  await vault.close();

  const database = await Database.open(SHARED_DB_NAME);
  const client = database.client();
  try {
    const [row] = await client.execute(
      "SELECT id, salt, iv, created_at, authentication FROM vaults WHERE id = ?",
      (result) => ({
        id: parseText(result, "id"),
        salt: parseText(result, "salt"),
        iv: parseText(result, "iv"),
        createdAt: parseText(result, "created_at"),
        authentication: parseText(result, "authentication"),
      }),
      [dbParam(id)]
    );
    if (!row) throw new Error("Missing created vault");
    const meta = { id: row.id, salt: row.salt, iv: row.iv, createdAt: row.createdAt };
    const proof = JSON.parse(row.authentication);
    const envelope = proof.accountKeyEnvelope;
    const wrappingKey = await deriveKey(password, fromBase64(row.salt));
    const rawAccountKey = new Uint8Array(
      await crypto.subtle.decrypt(
        {
          name: "AES-GCM",
          iv: fromBase64(envelope.wrappedAccountKey.nonce),
          additionalData: accountKeyAdditionalData(meta),
        },
        wrappingKey,
        fromBase64(envelope.wrappedAccountKey.ciphertext)
      )
    );
    try {
      const nonce = crypto.getRandomValues(new Uint8Array(12));
      const ciphertext = await crypto.subtle.encrypt(
        { name: "AES-GCM", iv: nonce },
        wrappingKey,
        rawAccountKey
      );
      proof.accountKeyEnvelope = {
        version: 1,
        kdf: envelope.kdf,
        wrappedAccountKey: { ciphertext: toBase64(ciphertext), nonce: toBase64(nonce) },
      };
      await client.executeRaw("UPDATE vaults SET authentication = ? WHERE id = ?", [
        dbParam(JSON.stringify(proof)),
        dbParam(id),
      ]);
    } finally {
      rawAccountKey.fill(0);
    }
  } finally {
    client.close();
    database.close();
  }

  const before = await persistedState();
  await expect(unlockVault(password, id)).rejects.toThrow(/unsupported.*vault format/i);
  expect(await persistedState()).toEqual(before);
});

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
  }).rejects.toThrow("Invalid Password Manager account key envelope.");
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
    authentication.accountKeyEnvelope.version = 3;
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

it("rejects a valid but substituted public key when unlocking", async () => {
  const password = "substituted-public-key-password";
  const vault = await createVault(password, "Public key substitution");
  const id = vault.id;
  await vault.close();

  const keyPair = (await crypto.subtle.generateKey(
    {
      name: "RSA-OAEP",
      modulusLength: 2048,
      publicExponent: new Uint8Array([1, 0, 1]),
      hash: "SHA-256",
    },
    true,
    ["encrypt", "decrypt"]
  )) as CryptoKeyPair;
  const substitutedPublicKey = toBase64(await crypto.subtle.exportKey("spki", keyPair.publicKey));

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
    authentication.accountKeyEnvelope.asymmetricKeys.publicKey = substitutedPublicKey;
    await client.executeRaw("UPDATE vaults SET authentication = ? WHERE id = ?", [
      dbParam(JSON.stringify(authentication)),
      dbParam(id),
    ]);
  } finally {
    client.close();
    database.close();
  }

  await expect(unlockVault(password, id)).rejects.toThrow();
}, 30000);

it("rejects an account key envelope after its vault context changes", async () => {
  const password = "vault-context-mismatch-password";
  const vault = await createVault(password, "Vault context mismatch");
  const id = vault.id;
  await vault.close();

  const database = await openSharedDatabase();
  const client = database.client();
  try {
    const [row] = await client.execute(
      "SELECT id, salt, iv, created_at, authentication FROM vaults WHERE id = ?",
      (result) => ({
        id: parseText(result, "id"),
        salt: parseText(result, "salt"),
        iv: parseText(result, "iv"),
        createdAt: parseText(result, "created_at"),
        authentication: parseText(result, "authentication"),
      }),
      [dbParam(id)]
    );
    if (!row) throw new Error("Missing created vault");
    const meta = { id: row.id, salt: row.salt, iv: row.iv, createdAt: row.createdAt };
    const changedMeta = {
      ...meta,
      createdAt: new Date(Date.parse(meta.createdAt) + 1000).toISOString(),
    };
    const proof = JSON.parse(row.authentication);
    const wrappingKey = await deriveKey(password, fromBase64(row.salt));
    const changedAuthentication = await createAuthentication(
      wrappingKey,
      changedMeta,
      "Vault context mismatch",
      proof.accountKeyEnvelope
    );
    await client.executeRaw("UPDATE vaults SET created_at = ?, authentication = ? WHERE id = ?", [
      dbParam(changedMeta.createdAt),
      dbParam(changedAuthentication),
      dbParam(id),
    ]);
  } finally {
    client.close();
    database.close();
  }

  await expect(unlockVault(password, id)).rejects.toThrow();
}, 30000);

it("rewraps the master password without changing record ciphertext or the RSA pair", async () => {
  const oldPassword = "original-master-password";
  const newPassword = "replacement-master-password";
  const vault = await createVault(oldPassword, "Master password rewrap");
  const id = vault.id;
  const originalPublicKey = vault.publicKey;
  await vault.encryptAndStore(secureNote("Ciphertext must not change"));
  await vault.saveLockSettings({ timeoutMinutes: 15 });
  await vault.close();

  async function encryptedRecords() {
    const database = await openSharedDatabase();
    const client = database.client();
    try {
      return await client.execute(
        "SELECT id, ciphertext, nonce FROM secrets WHERE vault_id = ? ORDER BY id",
        (row) => ({
          id: parseText(row, "id"),
          ciphertext: parseText(row, "ciphertext"),
          nonce: parseText(row, "nonce"),
        }),
        [dbParam(id)]
      );
    } finally {
      client.close();
      database.close();
    }
  }

  const before = await encryptedRecords();
  const unlocked = await unlockVault(oldPassword, id);
  try {
    await expect(unlocked.rewrapMasterPassword("incorrect-password", newPassword)).rejects.toThrow(
      "Wrong password"
    );
    await unlocked.rewrapMasterPassword(oldPassword, newPassword);
    expect(unlocked.publicKey).toBe(originalPublicKey);
  } finally {
    await unlocked.close();
  }
  expect(await encryptedRecords()).toEqual(before);
  await expect(unlockVault(oldPassword, id)).rejects.toThrow("Wrong password");

  const reopened = await unlockVault(newPassword, id);
  try {
    expect(reopened.publicKey).toBe(originalPublicKey);
    const publicKey = await crypto.subtle.importKey(
      "spki",
      fromBase64(originalPublicKey ?? ""),
      { name: "RSA-OAEP", hash: "SHA-256" },
      false,
      ["encrypt"]
    );
    const ciphertext = await crypto.subtle.encrypt(
      { name: "RSA-OAEP" },
      publicKey,
      new TextEncoder().encode("same account key pair")
    );
    const plaintext = await reopened.decryptWithPrivateKey(ciphertext);
    expect(new TextDecoder().decode(plaintext)).toBe("same account key pair");
    expect((await reopened.loadSecrets()).length).toBe(1);
    await expect(reopened.loadLockSettings()).resolves.toEqual({ timeoutMinutes: 15 });
  } finally {
    await reopened.close();
  }
}, 30000);
