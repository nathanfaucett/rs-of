// @vitest-environment playwright

import { afterEach, expect, it } from "vitest";
import { clearStorage, secureNote } from "../../test/utils";
import { fromBase64 } from "./storage/crypto";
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

it("unlocks current v2 authentication rows that do not have an account envelope", async () => {
  const password = "legacy-v2-password";
  const vault = await createVault(password, "Legacy v2 test");
  const id = vault.id;
  await vault.encryptAndStore(secureNote("Legacy record"));
  await vault.close();

  const database = await openSharedDatabase();
  const client = database.client();
  try {
    const [value] = await client.execute(
      "SELECT authentication FROM vaults WHERE id = ?",
      (row) => parseText(row, "authentication"),
      [dbParam(id)]
    );
    if (!value) throw new Error("Missing legacy fixture vault");
    const authentication = JSON.parse(value);
    authentication.accountKeyEnvelope = undefined;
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
    expect((await reopened.loadSecrets())[0]?.name).toBe("Legacy record");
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
