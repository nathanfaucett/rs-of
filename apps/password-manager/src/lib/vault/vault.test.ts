// @vitest-environment playwright

import { Database, MigrationError } from "@ofsdk/sql";
import { afterEach, assert, expect, it, vi } from "vitest";
import { openSyncDatabase } from "$lib/auth/sync-databases";
import { userIdentityDatabaseName, userIdentityMigrations } from "$lib/user-identity";
import {
  changedMigrations,
  clearStorage,
  getStorageClient,
  secureNote,
  unlockVaultById,
} from "../../test/utils";
import { type VaultDatabase, VaultHandle } from "./encrypted-vault";
import type { Secret } from "./secrets/secret";
import { VaultSession } from "./session";
import { fromBase64 } from "./storage/crypto";
import { readSharedVaultBinding } from "./storage/local-shared-vaults";
import { openVaultDatabase } from "./storage/shared-database";
import {
  PRIMARY_VAULT_DATABASE_NAME,
  parseText,
  sharedEncryptedRows,
  vaultDatabaseName,
  vaultMigrations,
} from "./storage/vault-format";
import { createVault, deleteVault, joinSharedVault, listVaults } from "./vault";

afterEach(async () => {
  await clearStorage();
});

it("authenticates an empty vault after close and reopen", async () => {
  const name = `test-empty-${crypto.randomUUID()}`;
  const vault = await createVault("original-password", name);
  const id = vault.id;
  await vault.close();
  await expect(unlockVaultById("wrong-password", id)).rejects.toThrow("Wrong master password");
  const reopened = await unlockVaultById("original-password", id);
  try {
    expect(await reopened.loadSecrets()).toEqual([]);
  } finally {
    await reopened.close();
  }
}, 15000);

it("confirms the master password without changing the active vault session", async () => {
  const session = new VaultSession();
  try {
    await session.setupMasterPassword("synthetic-session-master");
    const started = await session.createVault("Confirmation vault");
    const handle = session.handle();
    assert(handle);
    const onCommit = vi.fn();
    const stop = handle.onCommit(onCommit);
    try {
      await expect(handle.confirmMasterPassword("wrong-password")).rejects.toThrow(
        "Wrong master password"
      );
      await expect(
        handle.confirmMasterPassword("synthetic-session-master")
      ).resolves.toBeUndefined();
      expect(session.handle()).toBe(handle);
      expect(await session.status()).toEqual(started);
      expect(onCommit).not.toHaveBeenCalled();
      expect(await handle.loadSecrets()).toEqual([]);
    } finally {
      stop();
    }

    const confirmation = expect(
      handle.confirmMasterPassword("synthetic-session-master")
    ).rejects.toThrow();
    await Promise.all([confirmation, session.lockVault()]);
    await expect(handle.confirmMasterPassword("synthetic-session-master")).rejects.toThrow(
      "Vault is locked"
    );
  } finally {
    session.dispose();
  }
}, 15000);

it("invalidates and notifies once for a committed write owned by the session watcher", async () => {
  const session = new VaultSession();
  try {
    await session.setupMasterPassword("synthetic-session-master");
    await session.createVault("Single commit watcher");
    const handle = session.handle();
    assert(handle);
    const invalidate = vi.spyOn(handle, "invalidateItemsCache");
    const refreshed = vi.fn();
    session.subscribeToCommits(refreshed);

    await handle.encryptAndStore(secureNote("One committed item"));

    await vi.waitFor(() => expect(refreshed).toHaveBeenCalledOnce());
    expect(invalidate).toHaveBeenCalledOnce();
  } finally {
    session.dispose();
  }
}, 15000);

it("does not return decrypted data when close races in-flight reads", async () => {
  const id = crypto.randomUUID();
  const plaintext = secureNote("Locked after decrypt");
  const secret = JSON.parse(plaintext) as Secret;
  let resolveDecryption!: (value: ArrayBuffer) => void;
  const decryption = new Promise<ArrayBuffer>((resolve) => {
    resolveDecryption = resolve;
  });
  const decrypt = vi.spyOn(crypto.subtle, "decrypt").mockReturnValue(decryption);
  const database: VaultDatabase = {
    async read<T>(sql: string) {
      return (
        sql.includes("FROM secrets")
          ? [{ id: secret.id, ciphertext: "YQ==", nonce: "MTIzNDU2Nzg5MDEy" }]
          : []
      ) as T[];
    },
    write: async () => {},
    writeBatch: async () => {},
    parseMeta: () => ({
      id,
      name: "Test vault",
      createdAt: "2026-01-01T00:00:00.000Z",
      status: "ready",
    }),
    encryptedRows: sharedEncryptedRows,
    close: async () => {},
  };
  const key = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, [
    "encrypt",
    "decrypt",
  ]);
  const vaultKey = crypto.getRandomValues(new Uint8Array(32));
  const vault = new VaultHandle(
    database,
    id,
    "Lock race",
    key,
    vaultKey,
    "2026-01-01T00:00:00.000Z"
  );

  try {
    const read = vault.loadSecrets();
    const snapshot = vault.readItems();
    const decrypted = vault.decryptSecret(secret);
    await vi.waitFor(() => expect(decrypt).toHaveBeenCalledTimes(3));
    await vault.close();
    resolveDecryption(new TextEncoder().encode(plaintext).buffer);
    await expect(read).rejects.toThrow("Vault is locked");
    await expect(snapshot).rejects.toThrow("Vault is locked");
    await expect(decrypted).rejects.toThrow("Vault is locked");
    await expect(vault.loadSecrets()).rejects.toThrow("Vault is locked");
    await expect(vault.loadFolders()).rejects.toThrow("Vault is locked");
    await expect(vault.readItems()).rejects.toThrow("Vault is locked");
    await expect(vault.decryptSecret(secret)).rejects.toThrow("Vault is locked");
    await expect(vault.encryptAndStore(plaintext)).rejects.toThrow("Vault is locked");
    await expect(vault.createFolder("Locked folder")).rejects.toThrow("Vault is locked");
    await expect(vault.loadLockSettings()).rejects.toThrow("Vault is locked");
    await expect(vault.saveLockSettings({ timeoutMinutes: 1 })).rejects.toThrow("Vault is locked");
    expect(() => vault.name).toThrow("Vault is locked");
  } finally {
    decrypt.mockRestore();
    await vault.close();
  }
}, 30000);

it("does not start a mutation write after close wins during encryption", async () => {
  const id = crypto.randomUUID();
  let resolveEncryption!: (value: ArrayBuffer) => void;
  const encryption = new Promise<ArrayBuffer>((resolve) => {
    resolveEncryption = resolve;
  });
  const encrypt = vi.spyOn(crypto.subtle, "encrypt").mockReturnValue(encryption);
  const writeBatch = vi.fn(async () => {});
  const database: VaultDatabase = {
    async read<T>() {
      return [] as T[];
    },
    write: async () => {},
    writeBatch,
    parseMeta: () => ({
      id,
      name: "Test vault",
      createdAt: "2026-01-01T00:00:00.000Z",
      status: "ready",
    }),
    encryptedRows: sharedEncryptedRows,
    close: async () => {},
  };
  const key = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, [
    "encrypt",
    "decrypt",
  ]);
  const vaultKey = crypto.getRandomValues(new Uint8Array(32));
  const vault = new VaultHandle(
    database,
    id,
    "Mutation lock race",
    key,
    vaultKey,
    "2026-01-01T00:00:00.000Z"
  );

  try {
    const mutation = vault.mutateItems({
      upsert: [JSON.parse(secureNote("Not stored")) as Secret],
    });
    await vi.waitFor(() => expect(encrypt).toHaveBeenCalledOnce());
    await vault.close();
    resolveEncryption(new Uint8Array([1]).buffer);
    await expect(mutation).rejects.toThrow("Vault is locked");
    expect(writeBatch).not.toHaveBeenCalled();
  } finally {
    encrypt.mockRestore();
    await vault.close();
  }
}, 30000);

it("waits for an accepted mutation write before close completes", async () => {
  const id = crypto.randomUUID();
  let resolveWrite!: () => void;
  const write = new Promise<void>((resolve) => {
    resolveWrite = resolve;
  });
  const writeBatch = vi.fn(() => write);
  const database: VaultDatabase = {
    async read<T>() {
      return [] as T[];
    },
    write: async () => {},
    writeBatch,
    parseMeta: () => ({
      id,
      name: "Test vault",
      createdAt: "2026-01-01T00:00:00.000Z",
      status: "ready",
    }),
    encryptedRows: sharedEncryptedRows,
    close: async () => {},
  };
  const key = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, [
    "encrypt",
    "decrypt",
  ]);
  const vaultKey = crypto.getRandomValues(new Uint8Array(32));
  const vault = new VaultHandle(
    database,
    id,
    "Mutation drain",
    key,
    vaultKey,
    "2026-01-01T00:00:00.000Z"
  );

  try {
    const mutation = vault.mutateItems({});
    await vi.waitFor(() => expect(writeBatch).toHaveBeenCalledOnce());
    let closeFinished = false;
    const closing = vault.close().then(() => {
      closeFinished = true;
    });
    await Promise.resolve();
    expect(closeFinished).toBe(false);
    resolveWrite();
    await closing;
    expect(closeFinished).toBe(true);
    await expect(mutation).rejects.toThrow("Vault is locked");
  } finally {
    resolveWrite();
    await vault.close();
  }
}, 30000);

it("creates a vault and reopens without repeating schema changes", async () => {
  const vault = await createVault(
    "test-only-master-password",
    `test-prepared-${crypto.randomUUID()}`
  );
  const id = vault.id;
  await vault.close();
  const entry = (await listVaults()).find((v) => v.id === id);
  if (!entry) throw new Error("Missing persisted vault identity");
  expect(entry.databaseName).toBe(PRIMARY_VAULT_DATABASE_NAME);
  const { client } = await getStorageClient(entry.databaseName);
  try {
    const tables = await client.execute("SELECT name FROM tables ORDER BY name", (row) =>
      parseText(row, "name")
    );
    expect(tables).toEqual([
      "_ofdb_migrations",
      "folders",
      "protected_vault_keys",
      "secrets",
      "vaults",
    ]);
    const vaultFields = await client.execute(
      "SELECT name FROM table_fields WHERE table = 'vaults' ORDER BY position",
      (row) => parseText(row, "name")
    );
    expect(vaultFields).toEqual(["id", "name", "created_at", "status"]);
    const metaResult = await client.executeRaw(`SELECT * FROM vaults WHERE id = ?`, [
      { type: "text", value: id },
    ]);
    expect(metaResult[0]?.rows.length).toBe(1);
    const protectedKeys = await client.execute(
      "SELECT ciphertext FROM protected_vault_keys WHERE vault_id = ?",
      (row) => parseText(row, "ciphertext"),
      [{ type: "text", value: id }]
    );
    expect(protectedKeys).toHaveLength(1);
    expect(fromBase64(protectedKeys[0] as string).byteLength).toBe(256);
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
  const reopened = await unlockVaultById("test-only-master-password", id);
  expect(reopened.id).toBe(id);
  await reopened.close();
}, 15000);

it("rejects a replica with an unsupported extra column", async () => {
  const vault = await createVault("test-only-master-password", "Extra column");
  await vault.close();
  const storage = await openSyncDatabase(vault.databaseName);
  const stage = await storage.database.stageHistory(storage.database, storage.records);
  const client = stage.client();
  try {
    await storage.validate(stage);
    await client.executeRaw(`ALTER TABLE secrets ADD COLUMN future_note TEXT`);
    await expect(storage.database.stageHistory(stage, storage.records)).rejects.toThrow(
      "Incompatible history table schemas"
    );
  } finally {
    client.close();
    stage.close();
    storage.database.close();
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
    const { client, close } = await getStorageClient(PRIMARY_VAULT_DATABASE_NAME);
    try {
      const [result] = await client.executeRaw(
        "SELECT ciphertext, nonce FROM secrets WHERE vault_id = ?",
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
    } finally {
      close();
    }
  } finally {
    await vault.close();
  }
  const unlocked = await unlockVaultById(password, vaultId);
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
  const reopened = await unlockVaultById(password, vaultId);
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
    const { client, close } = await getStorageClient(PRIMARY_VAULT_DATABASE_NAME);
    try {
      for (const table of ["secrets", "folders"]) {
        await client.executeRaw(`UPDATE ${table} SET updated_at = ? WHERE vault_id = ?`, [
          { type: "text", value },
          { type: "text", value: vault.id },
        ]);
      }
    } finally {
      close();
    }
  }

  const reopened = await unlockVaultById(password, vault.id);
  try {
    expect(await reopened.loadSecrets()).toEqual([expect.objectContaining({ id: item.id })]);
    expect(await reopened.loadFolders()).toEqual([folder]);
    expect(await reopened.loadLockSettings()).toEqual({ timeoutMinutes: 1 });

    await setTimestamp("not a timestamp");
    await expect(reopened.loadSecrets()).rejects.toThrow("SQL row parser failed");
    await expect(reopened.loadFolders()).rejects.toThrow("SQL row parser failed");
    expect(await reopened.loadLockSettings()).toEqual({ timeoutMinutes: 1 });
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
  expect(found).toEqual({
    id,
    label: name,
    status: "ready",
    databaseName: PRIMARY_VAULT_DATABASE_NAME,
  });
}, 15000);

it("reuses decrypted snapshots until a commit or successful write invalidates them", async () => {
  let reads = 0;
  const listeners = new Set<() => void>();
  const id = crypto.randomUUID();
  const database: VaultDatabase = {
    async read<T>() {
      reads++;
      return [] as T[];
    },
    write: async () => {
      for (const listener of listeners) listener();
    },
    writeBatch: async () => {
      for (const listener of listeners) listener();
    },
    parseMeta: () => ({
      id,
      name: "Test vault",
      createdAt: "2026-01-01T00:00:00.000Z",
      status: "ready",
    }),
    encryptedRows: sharedEncryptedRows,
    onCommit(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    close: async () => {},
  };
  const key = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, [
    "encrypt",
    "decrypt",
  ]);
  const vaultKey = crypto.getRandomValues(new Uint8Array(32));
  const vault = new VaultHandle(
    database,
    id,
    "Cached vault",
    key,
    vaultKey,
    "2026-01-01T00:00:00.000Z"
  );

  try {
    expect(listeners.size).toBe(1);
    await vault.readItems();
    await vault.readItems();
    expect(reads).toBe(2);

    for (const listener of listeners) listener();
    await vault.readItems();
    expect(reads).toBe(4);

    await vault.mutateItems({});
    await vault.readItems();
    expect(reads).toBe(6);
  } finally {
    await vault.close();
  }
  expect(listeners.size).toBe(0);
});

it("keeps caller mutations out of the cached decrypted snapshot", async () => {
  const vault = await createVault("snapshot-password", "Snapshot isolation");
  const secret = JSON.parse(secureNote("Original note")) as Secret;
  secret.fields = [{ name: "Label", value: "Original", type: "text" }];
  try {
    await vault.encryptAndStore(JSON.stringify(secret));
    const first = await vault.readItems();
    const field = first.items[0]?.fields[0];
    if (!field) throw new Error("Expected the stored field");
    field.value = "Caller mutation";

    const second = await vault.readItems();
    expect(second.items[0]?.fields[0]?.value).toBe("Original");
  } finally {
    await vault.close();
  }
});

it("gives each vault its own local database and deletes only that database", async () => {
  const password = "test-only-master-password";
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
  const first = await createVault(password, `test-primary-${crypto.randomUUID()}`);
  await first.encryptAndStore(plaintext);
  await first.createFolder("Test Folder");
  await first.saveLockSettings({ timeoutMinutes: 15 });
  const firstId = first.id;
  await first.close();

  const second = await createVault(password, `test-second-${crypto.randomUUID()}`);
  const secondId = second.id;
  await second.encryptAndStore(plaintext);
  await second.close();

  const identities = await listVaults();
  const primary = identities.find((vault) => vault.id === firstId);
  const joined = identities.find((vault) => vault.id === secondId);
  if (!primary || !joined) throw new Error("Missing vault identities");
  expect(primary.databaseName).toBe(PRIMARY_VAULT_DATABASE_NAME);
  expect(joined.databaseName).toBe(vaultDatabaseName(secondId));
  expect(identities).toHaveLength(2);

  const { client } = await getStorageClient(joined.databaseName);
  try {
    const secrets = await client.executeRaw(`SELECT * FROM secrets WHERE vault_id = ?`, [
      { type: "text", value: secondId },
    ]);
    expect(secrets[0]?.rows.length).toBe(1);
    const primaryRows = await client.executeRaw(`SELECT * FROM vaults WHERE id = ?`, [
      { type: "text", value: firstId },
    ]);
    expect(primaryRows[0]?.rows.length).toBe(0);
  } finally {
    client.close();
  }

  await deleteVault(secondId);
  const afterDelete = await listVaults();
  expect(afterDelete.map((vault) => vault.id)).toEqual([firstId]);
  const primaryAfterDelete = await getStorageClient(PRIMARY_VAULT_DATABASE_NAME);
  try {
    const kept = await primaryAfterDelete.client.executeRaw(
      `SELECT * FROM secrets WHERE vault_id = ?`,
      [{ type: "text", value: firstId }]
    );
    expect(kept[0]?.rows.length).toBe(1);
  } finally {
    primaryAfterDelete.close();
  }
}, 20000);

it("binds a shared vault without writing local SQL history, even on retry", async () => {
  const subject = crypto.randomUUID();
  const vaultId = crypto.randomUUID();
  const resourceId = crypto.randomUUID();
  const databaseName = await joinSharedVault(vaultId, resourceId, subject);
  await expect(joinSharedVault(vaultId, resourceId, subject)).resolves.toBe(databaseName);
  const otherSubject = crypto.randomUUID();
  const otherName = await joinSharedVault(vaultId, resourceId, otherSubject);
  expect(otherName).not.toBe(databaseName);
  expect(await readSharedVaultBinding(databaseName)).toMatchObject({ resourceId, subject });
  expect(await readSharedVaultBinding(otherName)).toMatchObject({
    resourceId,
    subject: otherSubject,
  });
  expect(await listVaults()).toEqual([]);
  const database = await openVaultDatabase(databaseName);
  try {
    expect(await database.initialRestoreIsEligible()).toBe(true);
  } finally {
    database.close();
  }
}, 20000);

it("rejects a valid vault snapshot for a different shared vault", async () => {
  const other = await createVault("synthetic-vault-password", "Other vault");
  const sharedName = await joinSharedVault(crypto.randomUUID(), crypto.randomUUID(), "member");
  const storage = await openSyncDatabase(sharedName);
  const stage = await openVaultDatabase(other.databaseName);
  try {
    await expect(storage.validate(stage)).rejects.toThrow("exactly the bound vault");
  } finally {
    stage.close();
    storage.database.close();
    await other.close();
  }
}, 20000);

it.each([
  ["vault", async () => vaultDatabaseName(crypto.randomUUID()), vaultMigrations],
  ["User identity", () => userIdentityDatabaseName("member"), userIdentityMigrations],
] as const)("rejects a %s replica that ran different SQL", async (_kind, databaseName, files) => {
  const storage = await openSyncDatabase(await databaseName());
  const stage = await Database.inMemory();
  const client = stage.client();
  try {
    await client.migrate(changedMigrations(files));
    await expect(storage.validate(stage)).rejects.toThrow(MigrationError);
    expect(await storage.database.initialRestoreIsEligible()).toBe(true);
  } finally {
    client.close();
    stage.close();
    storage.database.close();
  }
});

it.each([
  ["vault", async () => vaultDatabaseName(crypto.randomUUID())],
  ["User identity", () => userIdentityDatabaseName("member")],
] as const)("rejects an empty %s replica", async (_kind, databaseName) => {
  const storage = await openSyncDatabase(await databaseName());
  const stage = await Database.inMemory();
  try {
    await expect(storage.validate(stage)).rejects.toThrow();
  } finally {
    stage.close();
    storage.database.close();
  }
});
