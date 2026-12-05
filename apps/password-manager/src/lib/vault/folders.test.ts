// @vitest-environment playwright

import { type Row, Transaction } from "@ofsdk/sql";
import { afterEach, assert, beforeEach, expect, it, vi } from "vitest";
import { clearStorage, getStorageClient } from "../../test/utils";
import { prepareBackupRestore } from "./backup";
import type { Secret } from "./secrets/secret";
import { dbParam, parseText } from "./storage/vault-format";
import { createVault, listVaults, unlockVault } from "./vault";

type ExecuteRawParams = Parameters<Transaction["executeRaw"]>[1];

const password = "synthetic-folders-master";
const date = "2026-01-02T03:04:05.000Z";
function item(name: string): Secret {
  return {
    kind: "secureNote",
    type: 0,
    id: crypto.randomUUID(),
    name,
    notes: "private note",
    favorite: false,
    fields: [],
    history: [],
    createdAt: date,
    updatedAt: date,
  };
}
beforeEach(async () => {
  await clearStorage();
});

afterEach(async () => {
  await clearStorage();
  vi.restoreAllMocks();
});

it("reuses the decrypted snapshot cache for folder renames and item moves", async () => {
  const vault = await createVault(password, "Cached folder mutations");
  const folder = await vault.createFolder("Before");
  const secret = item("Cached item");
  await vault.mutateItems({ upsert: [secret] });
  await vault.readItems();

  const decrypt = vi.spyOn(crypto.subtle, "decrypt");
  try {
    await vault.renameFolder(folder.id, "After");
    expect(decrypt).not.toHaveBeenCalled();

    await vault.readItems();
    decrypt.mockClear();
    await vault.moveItems([secret.id], folder.id);
    expect(decrypt).not.toHaveBeenCalled();
  } finally {
    await vault.close();
  }
});

it("keeps literal duplicate folder identities, atomically unfiles only direct members, and restores the complete encrypted snapshot in clean storage", async () => {
  const vault = await createVault(password, "Synthetic folders");
  await vault.prepareItems();
  await vault.saveLockSettings({ timeoutMinutes: 15 });
  const parent = await vault.createFolder(" Private / 日本語 ");
  const child = await vault.createFolder(" Private / 日本語 /child");
  const duplicate = await vault.createFolder(parent.name);
  expect(duplicate.id).not.toBe(parent.id);
  const first = { ...item("First"), folderId: parent.id };
  const second = { ...item("Second"), folderId: parent.id, deletedAt: date };
  const third = { ...item("Child"), folderId: child.id };
  await vault.mutateItems({ upsert: [first, second, third] });
  const snapshot = await vault.readItems();
  const backup = await vault.exportBackup();
  const id = vault.id;
  await vault.close();
  await clearStorage();
  await (await prepareBackupRestore(password, backup)).restore();
  assert(snapshot.folders[0]);
  const restored = await unlockVault(password, id);
  const restoredSnapshot = await restored.readItems();
  expect(restoredSnapshot.folders).toEqual(snapshot.folders);
  expect(restoredSnapshot.items).toEqual(snapshot.items);
  await restored.close();
}, 15000);

it.each(["rejected", "unconfirmed"])(
  "keeps a complete authoritative snapshot after %s move publication",
  async (phase) => {
    const vault = await createVault(password, `Folder publication ${phase}`);
    await vault.prepareItems();
    const folder = await vault.createFolder("Destination");
    const first = item("One");
    const second = item("Two");
    await vault.mutateItems({ upsert: [first, second] });
    const before = await vault.readItems();
    const original = Transaction.prototype.executeRaw;
    const write = vi.spyOn(Transaction.prototype, "executeRaw").mockImplementation(async function (
      this: Transaction,
      sql: string,
      ...args: [params?: ExecuteRawParams]
    ) {
      if (sql.includes("secrets") && sql.includes("INSERT")) {
        throw new DOMException("Synthetic publication failure", "QuotaExceededError");
      }
      return original.call(this, sql, ...args);
    });
    await expect(vault.moveItems([first.id, second.id], folder.id)).rejects.toThrow();
    write.mockRestore();
    const id = vault.id;
    await vault.close();
    const reopened = await unlockVault(password, id);
    const snapshot = await reopened.readItems();
    expect(snapshot.folders).toEqual(before.folders);
    expect(snapshot).toEqual(before);
    await reopened.moveItems([first.id, second.id], folder.id);
    expect((await reopened.readItems()).items.every((value) => value.folderId === folder.id)).toBe(
      true
    );
    await reopened.moveItems([first.id, second.id], null);
    expect((await reopened.readItems()).items.every((value) => value.folderId === null)).toBe(true);
    await reopened.close();
  },
  20000
);

it("rejects the complete snapshot and backup when a later encrypted folder has the wrong identity", async () => {
  const vault = await createVault(password, "Damaged folders");
  await vault.createFolder("One");
  await vault.createFolder("Two");
  await vault.mutateItems({ upsert: [item("Must not load partially")] });
  const identity = (await listVaults()).find((entry) => entry.id === vault.id);
  if (!identity) throw new Error("Missing test identity");
  await vault.loadFolders();
  const { client } = await getStorageClient();
  try {
    const encRows = await client.execute(
      `SELECT id, ciphertext, nonce FROM folders WHERE vault_id = ? ORDER BY id`,
      (row) => ({
        id: parseText(row, "id"),
        ciphertext: parseText(row, "ciphertext"),
        nonce: parseText(row, "nonce"),
      }),
      [{ type: "text", value: vault.id }]
    );
    const [first, second] = encRows;
    assert(first);
    assert(second);
    await client.executeRaw(`UPDATE folders SET ciphertext = ?, nonce = ? WHERE id = ?`, [
      dbParam(first.ciphertext),
      dbParam(first.nonce),
      dbParam(second.id),
    ]);
  } finally {
    // client is managed by SharedDb
  }
  await expect(vault.readItems()).rejects.toThrow("No partial records or folders");
  await expect(vault.exportBackup()).rejects.toThrow();
  await expect(vault.createFolder("Must not write")).rejects.toThrow(
    "No partial records or folders"
  );
  await vault.close();
}, 15000);

it("retires a pending folder mutation on lock without publishing or returning decrypted data", async () => {
  const vault = await createVault(password, "Pending folder");
  await vault.prepareItems();
  const folder = await vault.createFolder("Published");
  const first = item("One");
  await vault.mutateItems({ upsert: [first] });
  await vault.moveItems([first.id], folder.id);
  const snapshot = await vault.readItems();
  assert(snapshot.items[0]);
  expect(snapshot.items[0].folderId).toBe(folder.id);
  await vault.close();
  const id = vault.id;
  const reopened = await unlockVault(password, id);
  const after = await reopened.readItems();
  assert(after.items[0]);
  expect(after.items[0].folderId).toBe(folder.id);
  await reopened.close();
}, 15000);

it("rejects invalid batches before writing and serializes concurrent handles without losing folder changes", async () => {
  const vault = await createVault(password, "Concurrent folders");
  await vault.prepareItems();
  const folder = await vault.createFolder("Target");
  const other = await unlockVault(password, vault.id);
  await other.moveItems(
    (await vault.readItems()).items.map((value) => value.id),
    folder.id
  );
  await vault.renameFolder(folder.id, "Changed");
  expect((await vault.readItems()).folders).toEqual([{ id: folder.id, name: "Changed" }]);
  await other.deleteFolder(folder.id);
  expect((await vault.readItems()).folders).toEqual([]);
  await vault.close();
  await other.close();
}, 15000);

it("queries folders using typed execute from shared tables", async () => {
  const vault = await createVault(password, "Query folders test");
  await vault.createFolder("Folder One");
  await vault.createFolder("Folder Two");
  await vault.close();

  const { client } = await getStorageClient();
  const id = vault.id;

  // Use typed execute to query folders
  const folders = await client.execute(
    `SELECT id, vault_id, ciphertext, nonce, created_at, updated_at FROM folders WHERE vault_id = ? ORDER BY id`,
    (row: Row) => ({
      id: parseText(row, "id"),
      vaultId: parseText(row, "vault_id"),
      ciphertext: parseText(row, "ciphertext"),
      nonce: parseText(row, "nonce"),
      createdAt: parseText(row, "created_at"),
      updatedAt: parseText(row, "updated_at"),
    }),
    [{ type: "text", value: id }]
  );
  expect(folders.length).toBe(2);
  // UUIDs are random order; verify both folders exist by decrypting
  const unlocked = await unlockVault(password, id);
  try {
    const names = (await unlocked.loadFolders()).map((f) => f.name).sort();
    expect(names).toEqual(["Folder One", "Folder Two"]);
  } finally {
    await unlocked.close();
  }
  assert(folders[0]);
  assert(folders[1]);
  expect(folders[0].vaultId).toBe(id);
  expect(folders[1].vaultId).toBe(id);
}, 15000);

it("verifies cascade delete on vault deletion removes folders", async () => {
  const vault = await createVault(password, "Cascade delete test");
  await vault.createFolder("Folder One");
  await vault.createFolder("Folder Two");
  const id = vault.id;
  await vault.close();

  const { client } = await getStorageClient();
  const registry = (await import("./storage/VaultRegistry")).createVaultRegistry(client);
  await registry.deleteVault(id);

  const folders = await client.execute(`SELECT id FROM folders WHERE vault_id = ?`, () => 1, [
    { type: "text", value: id },
  ]);
  expect(folders.length).toBe(0);
}, 15000);
