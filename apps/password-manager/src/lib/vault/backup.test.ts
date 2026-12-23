// @vitest-environment playwright
import { afterEach, assert, expect, it } from "vitest";
import { clearStorage, unlockVaultById } from "../../test/utils";
import { exportVaultBackup, OLD_BACKUP, prepareBackupRestore } from "./backup";
import { backupLengthOf, tamper } from "./backup-fixtures";
import { localVaultDatabaseNames } from "./storage/local-databases";
import { createVault, listVaults, unlockVault } from "./vault";

afterEach(async () => {
  await clearStorage();
});

it("restores an encrypted backup on a clean profile with the export password", async () => {
  const password = "backup-master-password";
  const vault = await createVault(password, "Backed up vault");
  const secret = await vault.encryptAndStore(
    JSON.stringify({
      kind: "secureNote",
      type: 0,
      id: crypto.randomUUID(),
      name: "Backed up note",
      notes: "private note",
      favorite: false,
      fields: [],
      history: [],
      createdAt: new Date().toISOString(),
      updatedAt: new Date().toISOString(),
    })
  );
  const typedItems = [
    { kind: "card", card: { number: "00001234", code: null } },
    { kind: "identity", identity: { passportNumber: "synthetic-passport" } },
    { kind: "sshKey", sshKey: { privateKey: "synthetic private key\nsecond line" } },
  ];
  const timestamp = new Date().toISOString();
  for (const item of typedItems) {
    await vault.encryptAndStore(
      JSON.stringify({
        ...item,
        id: crypto.randomUUID(),
        name: `Backed up ${item.kind}`,
        createdAt: timestamp,
        updatedAt: timestamp,
      })
    );
  }
  const folder = await vault.createFolder("Backed up folder");
  await vault.saveLockSettings({ timeoutMinutes: 15 });
  const id = vault.id;
  const backup = await exportVaultBackup(vault);
  expect(backup).not.toContain("00001234");
  expect(backup).not.toContain("synthetic-passport");
  expect(backup).not.toContain("synthetic private key");
  await vault.close();
  await clearStorage();
  expect(await localVaultDatabaseNames()).toEqual([]);

  const prepared = await prepareBackupRestore(password, backup);
  expect(prepared.id).toBe(id);
  expect(prepared.label).toBe("Backed up vault");
  expect(prepared.recordCount).toBe(3 + typedItems.length);
  const identity = await prepared.restore();

  const restored = await unlockVault(password, identity);
  try {
    expect(await restored.loadLockSettings()).toEqual({ timeoutMinutes: 15 });
    const secrets = await restored.loadSecrets();
    expect(secrets.map((row) => row.id)).toContain(secret.id);
    expect((await restored.readItems()).items).toEqual(
      expect.arrayContaining(typedItems.map((item) => expect.objectContaining(item)))
    );
    expect(await restored.decryptSecret(secret)).toContain("private note");
    expect((await restored.loadFolders()).map((row) => row.id)).toEqual([folder.id]);
  } finally {
    await restored.close();
  }
}, 45000);

it("refuses a tampered protected key row or identity record without any write", async () => {
  const password = "backup-tamper-password";
  const vault = await createVault(password, "Tampered backup");
  const backup = await exportVaultBackup(vault);
  await vault.close();
  await clearStorage();

  const tamperedKey = tamper(backup, (payload) => {
    payload.protectedKey["ciphertext"] = "AA==";
  });
  await expect(prepareBackupRestore(password, tamperedKey)).rejects.toThrow(
    "Invalid Password Manager backup."
  );

  const tamperedIdentity = tamper(backup, (payload) => {
    payload.identity["salt"] = "AA==";
  });
  await expect(prepareBackupRestore(password, tamperedIdentity)).rejects.toThrow(
    "Invalid Password Manager User identity."
  );

  const damagedCiphertext = tamper(backup, (payload) => {
    const bytes = Uint8Array.from(atob(payload.identity["ciphertext"] as string), (code) =>
      code.charCodeAt(0) === 0 ? 1 : 0
    );
    payload.identity["ciphertext"] = btoa(String.fromCharCode(...bytes));
  });
  await expect(prepareBackupRestore(password, damagedCiphertext)).rejects.toThrow(
    "Wrong password or damaged User identity private key."
  );

  expect(await localVaultDatabaseNames()).toEqual([]);
  expect(await listVaults()).toEqual([]);
}, 45000);

it("refuses a restore over an existing vault and an old-format backup", async () => {
  const password = "backup-overwrite-password";
  const vault = await createVault(password, "Existing vault");
  const backup = await exportVaultBackup(vault);
  await vault.close();

  await expect(prepareBackupRestore(password, backup)).rejects.toThrow(
    "This vault ID already exists on this device."
  );
  await expect(prepareBackupRestore(password, "{}")).rejects.toThrow(OLD_BACKUP);
  await expect(prepareBackupRestore(password, "not json")).rejects.toThrow(OLD_BACKUP);
}, 45000);

it("keeps the exported plaintext out of the backup file", async () => {
  const password = "backup-plaintext-password";
  const vault = await createVault(password, "Ciphertext only");
  await vault.encryptAndStore(
    JSON.stringify({
      kind: "secureNote",
      type: 0,
      id: crypto.randomUUID(),
      name: "Secret note",
      notes: "never in the file",
      favorite: false,
      fields: [],
      history: [],
      createdAt: new Date().toISOString(),
      updatedAt: new Date().toISOString(),
    })
  );
  const backup = await exportVaultBackup(vault);
  await vault.close();

  expect(backupLengthOf(backup)).toBeLessThan(16 * 1024 * 1024);
  expect(backup).not.toContain("never in the file");
  expect(backup).not.toContain(password);
  const [listed] = await listVaults();
  assert(listed);
  await expect(unlockVaultById(password, listed.id)).resolves.toBeDefined();
}, 45000);
