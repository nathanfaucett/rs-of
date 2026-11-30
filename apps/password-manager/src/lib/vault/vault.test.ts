// @vitest-environment playwright
import { afterEach, assert, expect, it } from "vitest";
import { clearStorage, getStorageClient, secureNote } from "../../test/utils";
import { parseText } from "./storage/schema";
import { openSharedDatabase } from "./storage/shared-database";
import { createVault, listVaults, unlockVault } from "./vault";

afterEach(async () => {
  await clearStorage();
});

it("authenticates an empty vault after close and reopen", async () => {
  const name = `test-empty-${crypto.randomUUID()}`;
  const vault = await createVault("original-password", name);
  const id = vault.id;
  await vault.close();
  await expect(unlockVault("wrong-password", id)).rejects.toThrow("Wrong password");
  const reopened = await unlockVault("original-password", id);
  try {
    expect(await reopened.loadSecrets()).toEqual([]);
  } finally {
    await reopened.close();
  }
}, 15000);

it("creates a vault and reopens without repeating schema changes", async () => {
  const vault = await createVault(
    "test-only-master-password",
    `test-prepared-${crypto.randomUUID()}`
  );
  const id = vault.id;
  await vault.close();
  const entry = (await listVaults()).find((v) => v.id === id);
  if (!entry) throw new Error("Missing persisted vault identity");
  const { client } = await getStorageClient();
  try {
    const tables = await client.execute("SELECT name FROM tables ORDER BY name", (row) =>
      parseText(row, "name")
    );
    expect(tables).toEqual(["folders", "lock_settings", "secrets", "vaults"]);
    const vaultFields = await client.execute(
      "SELECT name FROM table_fields WHERE table = 'vaults' ORDER BY position",
      (row) => parseText(row, "name")
    );
    expect(vaultFields).toEqual([
      "id",
      "name",
      "salt",
      "iv",
      "created_at",
      "authentication",
      "status",
    ]);
    const metaResult = await client.executeRaw(`SELECT * FROM vaults WHERE id = ?`, [
      { type: "text", value: id },
    ]);
    expect(metaResult[0]?.rows.length).toBe(1);
    const secretsResult = await client.executeRaw(`SELECT * FROM secrets WHERE vault_id = ?`, [
      { type: "text", value: id },
    ]);
    expect(secretsResult[0]?.rows.length).toBe(0);
    const foldersResult = await client.executeRaw(`SELECT * FROM folders WHERE vault_id = ?`, [
      { type: "text", value: id },
    ]);
    expect(foldersResult[0]?.rows.length).toBe(0);
  } finally {
  }
  const reopened = await unlockVault("test-only-master-password", id);
  expect(reopened.id).toBe(id);
  await reopened.close();
}, 15000);

it("rejects an unsupported extra column without changing retained history", async () => {
  const name = `test-unsupported-schema-${crypto.randomUUID()}`;
  const vault = await createVault("test-only-master-password", name);
  const id = vault.id;
  await vault.close();
  const database = await openSharedDatabase();
  const client = database.client();
  try {
    await client.executeRaw(`ALTER TABLE secrets ADD COLUMN future_note TEXT`);
    const before = await database.historyRevision();
    await expect(unlockVault("test-only-master-password", id)).rejects.toThrow();
    expect(await database.historyRevision()).toEqual(before);
  } finally {
    client.close();
    database.close();
  }
}, 15000);

it("persists encrypted logins across lock/unlock and permanently removes a deleted login", async () => {
  const name = `test-crud-${crypto.randomUUID()}`;
  const password = "test-only-master-password";
  const plaintext = JSON.stringify({
    kind: "login",
    id: crypto.randomUUID(),
    name: "Test login",
    username: "test-user",
    secret: "test-password",
    uris: [
      { uri: "https://example.com", match: "domain" },
      { uri: "https://example.org", match: "exact" },
    ],
    notes: "",
    favorite: false,
    fields: [],
    history: [],
    createdAt: new Date().toISOString(),
    updatedAt: new Date().toISOString(),
  });
  const vault = await createVault(password, name);
  const vaultId = vault.id;
  let id: string;
  try {
    const stored = await vault.encryptAndStore(plaintext);
    id = stored.id;
    const secrets = await vault.loadSecrets();
    expect(secrets.length).toBe(1);
    assert(secrets[0]);
    expect(secrets[0].id).toBe(id);
    expect("secret" in secrets[0] && secrets[0].secret).toBe("test-password");
    await vault.saveLockSettings({ timeoutMinutes: 1 });
    const { client, close } = await getStorageClient();
    try {
      for (const table of ["secrets", "lock_settings"]) {
        const [result] = await client.executeRaw(
          `SELECT ciphertext, nonce FROM ${table} WHERE vault_id = ?`,
          [{ type: "text", value: vaultId }]
        );
        expect(result?.rows).toEqual([
          [
            { type: "text", value: expect.stringMatching(/^[A-Za-z0-9+/]+=*$/) },
            { type: "text", value: expect.stringMatching(/^[A-Za-z0-9+/]{16}$/) },
          ],
        ]);
        expect(JSON.stringify(result?.rows)).not.toContain("test-password");
        expect(JSON.stringify(result?.rows)).not.toContain(password);
      }
    } finally {
      close();
    }
  } finally {
    await vault.close();
  }
  const unlocked = await unlockVault(password, vaultId);
  try {
    expect(unlocked.id).toBe(vaultId);
    expect(await unlocked.loadLockSettings()).toEqual({ timeoutMinutes: 1 });
    const records = await unlocked.loadSecrets();
    assert(records[0]);
    expect(await unlocked.decryptSecret(records[0])).toBe(plaintext);
    await unlocked.deleteSecret(id);
    expect(await unlocked.loadSecrets()).toEqual([]);
  } finally {
    await unlocked.close();
  }
  const reopened = await unlockVault(password, vaultId);
  try {
    expect(await reopened.loadSecrets()).toEqual([]);
  } finally {
    await reopened.close();
  }
}, 15000);

it("rejects malformed local timestamps", async () => {
  const password = "test-only-master-password";
  const vault = await createVault(password, "Local timestamps");
  const folder = await vault.createFolder("Local folder");
  const item = await vault.encryptAndStore(secureNote("Local note"));
  await vault.saveLockSettings({ timeoutMinutes: 1 });
  await vault.close();

  async function setTimestamp(value: string) {
    const { client, close } = await getStorageClient();
    try {
      for (const table of ["secrets", "folders", "lock_settings"]) {
        await client.executeRaw(`UPDATE ${table} SET updated_at = ? WHERE vault_id = ?`, [
          { type: "text", value },
          { type: "text", value: vault.id },
        ]);
      }
    } finally {
      close();
    }
  }

  const reopened = await unlockVault(password, vault.id);
  try {
    expect(await reopened.loadSecrets()).toEqual([expect.objectContaining({ id: item.id })]);
    expect(await reopened.loadFolders()).toEqual([folder]);
    expect(await reopened.loadLockSettings()).toEqual({ timeoutMinutes: 1 });

    await setTimestamp("not a timestamp");
    await expect(reopened.loadSecrets()).rejects.toThrow("SQL row parser failed");
    await expect(reopened.loadFolders()).rejects.toThrow("SQL row parser failed");
    await expect(reopened.loadLockSettings()).rejects.toThrow("SQL row parser failed");
  } finally {
    await reopened.close();
  }
}, 15000);

it("lists current vault identities", async () => {
  const name = `test-list-${crypto.randomUUID()}`;
  const vault = await createVault("password", name);
  const id = vault.id;
  await vault.close();
  const vaults = await listVaults();
  const found = vaults.find((v) => v.id === id);
  expect(found).toEqual({ id, name, status: "ready" });
}, 15000);

it("deletes vault and cascades to secrets, folders, lock_settings", async () => {
  const name = `test-delete-${crypto.randomUUID()}`;
  const vault = await createVault("password", name);
  const id = vault.id;
  const plaintext = JSON.stringify({
    kind: "secureNote",
    type: 0,
    id: crypto.randomUUID(),
    name: "Test",
    notes: "secret",
    favorite: false,
    fields: [],
    history: [],
    createdAt: new Date().toISOString(),
    updatedAt: new Date().toISOString(),
  });
  await vault.encryptAndStore(plaintext);
  await vault.createFolder("Test Folder");
  await vault.saveLockSettings({ timeoutMinutes: 15 });
  await vault.close();

  const { client } = await getStorageClient();
  const beforeSecrets = await client.executeRaw(`SELECT * FROM secrets WHERE vault_id = ?`, [
    { type: "text", value: id },
  ]);
  const beforeFolders = await client.executeRaw(`SELECT * FROM folders WHERE vault_id = ?`, [
    { type: "text", value: id },
  ]);
  const beforeLock = await client.executeRaw(`SELECT * FROM lock_settings WHERE vault_id = ?`, [
    { type: "text", value: id },
  ]);
  expect(beforeSecrets[0]?.rows.length).toBeGreaterThan(0);
  expect(beforeFolders[0]?.rows.length).toBeGreaterThan(0);
  expect(beforeLock[0]?.rows.length).toBeGreaterThan(0);

  const registry = (await import("./storage/VaultRegistry")).createVaultRegistry(client);
  await registry.deleteVault(id);

  const afterSecrets = await client.executeRaw(`SELECT * FROM secrets WHERE vault_id = ?`, [
    { type: "text", value: id },
  ]);
  const afterFolders = await client.executeRaw(`SELECT * FROM folders WHERE vault_id = ?`, [
    { type: "text", value: id },
  ]);
  const afterLock = await client.executeRaw(`SELECT * FROM lock_settings WHERE vault_id = ?`, [
    { type: "text", value: id },
  ]);
  const afterVault = await client.executeRaw(`SELECT * FROM vaults WHERE id = ?`, [
    { type: "text", value: id },
  ]);
  expect(afterSecrets[0]?.rows.length).toBe(0);
  expect(afterFolders[0]?.rows.length).toBe(0);
  expect(afterLock[0]?.rows.length).toBe(0);
  expect(afterVault[0]?.rows.length).toBe(0);
}, 15000);
