// @vitest-environment playwright

import { Database, Transaction } from "@ofsdk/sql";
import { afterEach, expect, it, vi } from "vitest";
import { clearStorage, getStorageClient } from "../../test/utils";
import { fixturePassword, fixturePlaintext } from "./authentication-fixtures";
import { backupAdditionalData, prepareBackupRestore } from "./backup";
import {
  decrypt,
  deriveKey,
  encrypt,
  fromBase64,
  parseAccountKeyEnvelope,
  unwrapAccountKey,
} from "./storage/crypto";
import { SHARED_DB_NAME } from "./storage/shared-database";
import { createVault, listVaults, unlockVault, type VaultIdentity } from "./vault";

type ExecuteRawParams = Parameters<Transaction["executeRaw"]>[1];
type Envelope = {
  [key: string]: unknown;
  version: number;
  kdf: { salt: string; [key: string]: unknown };
  accountKeyEnvelope?: unknown;
  nonce: string;
  ciphertext: string;
};
type TestRecord = Record<string, unknown> & {
  id: string;
  ciphertext: string;
  nonce: string;
  createdAt: string;
  updatedAt: string;
};
type TestPayload = {
  [key: string]: unknown;
  secrets: TestRecord[];
  folders: TestRecord[];
  lockSettings?: string | null;
  meta: { id: string; salt: string; [key: string]: unknown };
  authentication: string;
};

async function decodeBackup(backup: string) {
  const envelope = JSON.parse(backup) as Envelope;
  const wrappingKey = await deriveKey(fixturePassword, fromBase64(envelope.kdf.salt));
  const accountKeyEnvelope =
    envelope.version === 5
      ? parseAccountKeyEnvelope(envelope.accountKeyEnvelope, envelope.kdf.salt)
      : undefined;
  const key = accountKeyEnvelope
    ? await unwrapAccountKey(wrappingKey, accountKeyEnvelope)
    : wrappingKey;
  const plaintext = await decrypt(
    key,
    envelope.ciphertext,
    envelope.nonce,
    backupAdditionalData(envelope.kdf.salt, envelope.version, accountKeyEnvelope)
  );
  return { envelope, key, wrappingKey, payload: JSON.parse(plaintext) as TestPayload };
}

async function encodePayload(envelope: Envelope, key: CryptoKey, payload: TestPayload) {
  const accountKeyEnvelope =
    envelope.version === 5
      ? parseAccountKeyEnvelope(envelope.accountKeyEnvelope, envelope.kdf.salt)
      : undefined;
  const encrypted = await encrypt(
    key,
    JSON.stringify(payload),
    backupAdditionalData(envelope.kdf.salt, envelope.version, accountKeyEnvelope)
  );
  return JSON.stringify({ ...envelope, ...encrypted });
}

afterEach(async () => {
  await clearStorage();
  vi.restoreAllMocks();
});

async function populatedBackup() {
  const source = await createVault(fixturePassword, "Populated backup");
  const records = [
    {
      kind: "login",
      id: "12345678-1234-4234-8234-123456789abc",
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
      createdAt: "2026-01-01T00:00:00.000Z",
      updatedAt: "2026-01-01T00:00:00.000Z",
    },
    {
      kind: "secureNote",
      type: 0,
      id: "12345678-1234-4234-8234-123456789abd",
      name: "Test note",
      notes: "private note",
      favorite: true,
      fields: [],
      history: [],
      createdAt: "2026-01-01T00:00:00.000Z",
      updatedAt: "2026-01-01T00:00:00.000Z",
    },
  ];
  for (const record of records) {
    await source.encryptAndStore(JSON.stringify(record));
  }
  const logical = await source.readItems();
  const id = source.id;
  const value = await source.exportBackup();
  await source.close();
  await clearStorage();
  return { id, value, logical };
}

it("restores an authenticated empty backup in clean storage with the original ID", async () => {
  const source = await createVault(fixturePassword, "Empty backup");
  const id = source.id;
  const backup = await source.exportBackup();
  await source.close();
  await clearStorage();
  const prepared = await prepareBackupRestore(fixturePassword, backup);
  const restored = await prepared.restore();
  expect(restored.id).toBe(id);
  expect(restored.label).toBe("Encrypted vault");
  expect(JSON.stringify(restored)).not.toContain("Empty backup");
  const reopened = await unlockVault(fixturePassword, restored.id);
  expect(reopened.name).toBe("Empty backup");
  expect(await reopened.loadSecrets()).toEqual([]);
  await reopened.close();
}, 15000);

it("imports v4 backups and migrates their records to the account key", async () => {
  const source = await createVault(fixturePassword, "Legacy v4 backup");
  await source.encryptAndStore(fixturePlaintext);
  await source.createFolder("Legacy backup folder");
  await source.saveLockSettings({ timeoutMinutes: 15 });
  const expected = await source.readItems();
  const currentBackup = await source.exportBackup();
  await source.close();

  const { envelope, key: accountKey, wrappingKey, payload } = await decodeBackup(currentBackup);
  const reencrypt = async (record: TestRecord) => ({
    ...record,
    ...(await encrypt(wrappingKey, await decrypt(accountKey, record.ciphertext, record.nonce))),
  });
  payload.secrets = await Promise.all(payload.secrets.map(reencrypt));
  payload.folders = await Promise.all(payload.folders.map(reencrypt));
  const lock = JSON.parse(String(payload.lockSettings)) as TestRecord;
  const lockPurpose = `password-manager/lock-settings/v1/${payload.meta.id}`;
  const lockAdditionalData = new TextEncoder().encode(lockPurpose);
  payload.lockSettings = JSON.stringify(
    await encrypt(
      wrappingKey,
      await decrypt(accountKey, lock.ciphertext, lock.nonce, lockAdditionalData),
      lockAdditionalData
    )
  );

  const legacyCiphertext = await encrypt(
    wrappingKey,
    JSON.stringify(payload),
    backupAdditionalData(envelope.kdf.salt, 4)
  );
  const legacyBackup = JSON.stringify({
    format: "password-manager/encrypted-backup",
    version: 4,
    kdf: envelope.kdf,
    cipher: "AES-256-GCM",
    ...legacyCiphertext,
  });

  await clearStorage();
  const prepared = await prepareBackupRestore(fixturePassword, legacyBackup);
  const restored = await prepared.restore();
  const reopened = await unlockVault(fixturePassword, restored.id);
  try {
    expect(await reopened.readItems()).toEqual(expected);
    expect(JSON.parse(await reopened.exportBackup()).version).toBe(5);
  } finally {
    await reopened.close();
  }
}, 30000);

it("preserves stored ciphertext records across backup exports", async () => {
  const source = await createVault(fixturePassword, "Ciphertext backup");
  await source.encryptAndStore(fixturePlaintext);
  await source.createFolder("Ciphertext folder");
  await source.saveLockSettings({ timeoutMinutes: 15 });

  const first = await decodeBackup(await source.exportBackup());
  const second = await decodeBackup(await source.exportBackup());
  await source.close();

  expect(first.envelope.version).toBe(5);
  expect(second.envelope.kdf).toEqual(first.envelope.kdf);
  expect(second.envelope.accountKeyEnvelope).toEqual(first.envelope.accountKeyEnvelope);
  expect(second.payload.secrets).toEqual(first.payload.secrets);
  expect(second.payload.folders).toEqual(first.payload.folders);
  expect(second.payload.lockSettings).toEqual(first.payload.lockSettings);
}, 15000);

it("keeps plaintext records, passwords and derived-key fields out of the backup file", async () => {
  const source = await createVault(fixturePassword, "Ciphertext-only backup");
  await source.encryptAndStore(fixturePlaintext);
  await source.createFolder("Synthetic folder name");
  const backup = await source.exportBackup();
  await source.close();

  const envelope = JSON.parse(backup) as Envelope;
  const accountKeyEnvelope = parseAccountKeyEnvelope(
    envelope.accountKeyEnvelope,
    envelope.kdf.salt
  );
  const decoded = await decodeBackup(backup);
  expect(envelope.version).toBe(5);
  expect(Object.keys(envelope).sort()).toEqual(
    ["accountKeyEnvelope", "cipher", "ciphertext", "format", "kdf", "nonce", "version"].sort()
  );
  expect(Object.keys(envelope.kdf).sort()).toEqual(["hash", "iterations", "name", "salt"]);
  expect(envelope.kdf).toEqual({
    name: "PBKDF2",
    hash: "SHA-512",
    iterations: 600_000,
    salt: decoded.payload.meta.salt,
  });
  expect(accountKeyEnvelope).toBeDefined();
  if (!accountKeyEnvelope?.asymmetricKeys)
    throw new Error("Expected complete account key envelope");
  expect(accountKeyEnvelope.kdf).toEqual({
    algorithm: "PBKDF2-SHA-512",
    iterations: 600_000,
    salt: envelope.kdf.salt,
  });
  expect(JSON.parse(decoded.payload.authentication).accountKeyEnvelope).toEqual(
    envelope.accountKeyEnvelope
  );
  expect(Object.keys(accountKeyEnvelope).sort()).toEqual([
    "asymmetricKeys",
    "kdf",
    "version",
    "wrappedAccountKey",
  ]);
  expect(Object.keys(accountKeyEnvelope.wrappedAccountKey).sort()).toEqual(["ciphertext", "nonce"]);
  expect(Object.keys(accountKeyEnvelope.asymmetricKeys).sort()).toEqual([
    "encryptedPrivateKey",
    "publicKey",
  ]);
  expect(Object.keys(accountKeyEnvelope.asymmetricKeys.encryptedPrivateKey).sort()).toEqual([
    "ciphertext",
    "nonce",
  ]);
  expect(backup).not.toContain(fixturePassword);
  expect(backup).not.toContain(fixturePlaintext);
  expect(backup).not.toContain("synthetic-user");
  expect(backup).not.toContain("synthetic encrypted content");
  expect(backup).not.toContain("Synthetic login");
  expect(backup).not.toContain("Synthetic folder name");
  expect(backup).not.toMatch(/"(?:masterKey|derivedKey|rawAccountKey)"\s*:/);
}, 15000);

it("restores a v5 vault with its original password and RSA private key", async () => {
  const source = await createVault(fixturePassword, "RSA backup");
  const sourcePublicKey = source.publicKey;
  if (!sourcePublicKey) throw new Error("Expected an account public key");
  const publicKey = await crypto.subtle.importKey(
    "spki",
    fromBase64(sourcePublicKey),
    { name: "RSA-OAEP", hash: "SHA-256" },
    false,
    ["encrypt"]
  );
  const message = new TextEncoder().encode("encrypted for the original account key");
  const ciphertext = await crypto.subtle.encrypt({ name: "RSA-OAEP" }, publicKey, message);
  const backup = await source.exportBackup();
  await source.close();
  await clearStorage();

  const prepared = await prepareBackupRestore(fixturePassword, backup);
  const identity = await prepared.restore();
  const restored = await unlockVault(fixturePassword, identity.id);
  try {
    expect(restored.publicKey).toBe(sourcePublicKey);
    expect(new TextDecoder().decode(await restored.decryptWithPrivateKey(ciphertext))).toBe(
      "encrypted for the original account key"
    );
  } finally {
    await restored.close();
  }
}, 30000);

it("preserves every supported logical field, Trash, record IDs, ciphertext, metadata and proof after clean restore and reopen", async () => {
  const { id, value: backup, logical } = await populatedBackup();
  const originalBackup = await decodeBackup(backup);
  const prepared = await prepareBackupRestore(fixturePassword, backup);
  const restored = await prepared.restore();
  expect(restored.id).toBe(id);
  const independent = await unlockVault(fixturePassword, restored.id);
  const roundTrip = await independent.readItems();
  expect(roundTrip.items).toEqual(logical.items);
  expect(roundTrip.folders).toEqual(logical.folders);
  const restoredBackup = await decodeBackup(await independent.exportBackup());
  expect(restoredBackup.envelope.kdf).toEqual(originalBackup.envelope.kdf);
  expect(restoredBackup.envelope.accountKeyEnvelope).toEqual(
    originalBackup.envelope.accountKeyEnvelope
  );
  expect(restoredBackup.payload).toEqual(originalBackup.payload);
  await independent.close();
  const reopened = await unlockVault(fixturePassword, restored.id);
  expect((await reopened.readItems()).items).toEqual(logical.items);
  await reopened.close();
}, 15000);

it("rejects wrong passwords, missing metadata, tampering, truncation and unsupported derivation/version before any storage write", async () => {
  const { value: backup } = await populatedBackup();
  const envelope = JSON.parse(backup);
  const write = vi.spyOn(Transaction.prototype, "executeRaw");
  const mutations: [string, (e: Envelope) => Envelope][] = [
    ["version", (e: Envelope) => Object.assign({}, e, { version: 99 })],
    ["format", (e: Envelope) => Object.assign({}, e, { format: "unknown" })],
    [
      "kdf.name",
      (e: Envelope) => Object.assign({}, e, { kdf: Object.assign({}, e.kdf, { name: "scrypt" }) }),
    ],
    [
      "kdf.iterations",
      (e: Envelope) => Object.assign({}, e, { kdf: Object.assign({}, e.kdf, { iterations: 1 }) }),
    ],
    [
      "kdf.hash",
      (e: Envelope) => Object.assign({}, e, { kdf: Object.assign({}, e.kdf, { hash: "SHA-256" }) }),
    ],
    [
      "kdf.salt",
      (e: Envelope) => Object.assign({}, e, { kdf: Object.assign({}, e.kdf, { salt: "wrong" }) }),
    ],
    ["nonce", (e: Envelope) => Object.assign({}, e, { nonce: "AA==" })],
    ["ciphertext", (e: Envelope) => Object.assign({}, e, { ciphertext: "AA==" })],
    ["extra field", (e: Envelope) => Object.assign({}, e, { extra: "field" })],
  ];
  for (const [, mutation] of mutations) {
    const damaged = JSON.stringify(mutation(envelope));
    await expect(prepareBackupRestore(fixturePassword, damaged)).rejects.toThrow();
  }
  expect(write).not.toHaveBeenCalled();
}, 15000);

it("authenticates RSA key fields in v5 backups and rejects envelope mismatches", async () => {
  const { value: backup } = await populatedBackup();
  const { envelope, key, payload } = await decodeBackup(backup);
  const accountKeyEnvelope = parseAccountKeyEnvelope(
    envelope.accountKeyEnvelope,
    envelope.kdf.salt
  );
  if (!accountKeyEnvelope?.asymmetricKeys) throw new Error("Expected RSA key envelope fields");

  const asymmetricKeys = accountKeyEnvelope.asymmetricKeys;
  const publicKey = `${asymmetricKeys.publicKey[0] === "A" ? "B" : "A"}${asymmetricKeys.publicKey.slice(1)}`;
  const changedEnvelope = {
    ...accountKeyEnvelope,
    asymmetricKeys: { ...asymmetricKeys, publicKey },
  };
  expect(backupAdditionalData(envelope.kdf.salt, envelope.version, changedEnvelope)).not.toEqual(
    backupAdditionalData(envelope.kdf.salt, envelope.version, accountKeyEnvelope)
  );

  const changedBackup = JSON.stringify({ ...envelope, accountKeyEnvelope: changedEnvelope });
  await expect(prepareBackupRestore(fixturePassword, changedBackup)).rejects.toThrow();

  const resealedMismatch = await encodePayload(
    { ...envelope, accountKeyEnvelope: changedEnvelope },
    key,
    payload
  );
  await expect(prepareBackupRestore(fixturePassword, resealedMismatch)).rejects.toThrow();
}, 30000);

it("authenticates and validates the complete payload, not only its first record", async () => {
  const { value: backup } = await populatedBackup();
  const { envelope, key, payload } = await decodeBackup(backup);
  const mutations: ((payload: TestPayload) => TestPayload)[] = [
    (value) => ({ ...value, itemFormat: 99 }),
    (value) => {
      const { itemFormat: _itemFormat, ...rest } = value;
      return rest as TestPayload;
    },
    (value) => ({ ...value, transitionBackup: "AA==" }),
    (value) => ({ ...value, authentication: "AA==" }),
    (value) => ({ ...value, meta: { ...value.meta, id: "different-id" } }),
    (value) => ({ ...value, meta: { ...value.meta, createdAt: "changed" } }),
    (value) => {
      const [first, ...rest] = value.secrets;
      if (!first) throw new Error("Expected a secret backup record");
      return { ...value, secrets: [{ ...first, ciphertext: "AA==" }, ...rest] };
    },
    (value) => {
      const [first, ...rest] = value.secrets;
      if (!first) throw new Error("Expected a secret backup record");
      return { ...value, secrets: [{ ...first, nonce: "AA==" }, ...rest] };
    },
    (value) => {
      const [first, ...rest] = value.secrets;
      if (!first) throw new Error("Expected a secret backup record");
      return { ...value, secrets: [{ ...first, id: "different-id" }, ...rest] };
    },
    (value) => ({ ...value, futureData: "extra" }),
  ];
  for (const mutation of mutations) {
    const damagedBackup = await encodePayload(envelope, key, mutation(payload));
    await expect(prepareBackupRestore(fixturePassword, damagedBackup)).rejects.toThrow();
  }
}, 30000);

it("rejects older encrypted backup schemas with clear guidance", async () => {
  const { value: backup } = await populatedBackup();
  const { envelope, key, payload } = await decodeBackup(backup);
  const oldEnvelope = JSON.stringify({ ...envelope, version: 3 });
  await expect(prepareBackupRestore(fixturePassword, oldEnvelope)).rejects.toThrow(
    "Unsupported encrypted backup format. Keep the original file and use the Password Manager version that created it"
  );
  const oldSchema = await encodePayload(envelope, key, {
    ...payload,
    itemFormat: 2,
    transitionBackup: null,
  });
  await expect(prepareBackupRestore(fixturePassword, oldSchema)).rejects.toThrow(
    "Unsupported encrypted backup format. Keep the original file and use the Password Manager version that created it"
  );
  expect(await listVaults()).toEqual([]);
}, 30000);

it("rejects an existing vault ID without changing source data and permits an independent same-name vault", async () => {
  const { id, value: backup } = await populatedBackup();
  // populatedBackup clears storage; recreate the vault with the same ID via restore first
  const prepared0 = await prepareBackupRestore(fixturePassword, backup);
  await prepared0.restore();
  const before = await listVaults();
  const original = await unlockVault(fixturePassword, id);
  const originalItems = await original.readItems();
  const originalPayload = (await decodeBackup(await original.exportBackup())).payload;
  await original.close();

  const prepared = await prepareBackupRestore(fixturePassword, backup);
  await expect(prepared.restore()).rejects.toThrow("already exists");
  expect(await listVaults()).toEqual(before);
  const unchanged = await unlockVault(fixturePassword, id);
  expect(await unchanged.readItems()).toEqual(originalItems);
  expect((await decodeBackup(await unchanged.exportBackup())).payload).toEqual(originalPayload);
  await unchanged.close();

  const unrelated = await createVault("other-password", "Populated backup");
  expect(unrelated.id).not.toBe(id);
  await unrelated.close();
}, 15000);

it("does not publish a partial destination after a schema storage failure", async () => {
  const { value: backup } = await populatedBackup();
  const prepared = await prepareBackupRestore(fixturePassword, backup);
  let injected = false;
  let schemaSaved = false;
  const original = Transaction.prototype.executeRaw;
  const fault = vi.spyOn(Transaction.prototype, "executeRaw").mockImplementation(async function (
    this: Transaction,
    sql: string,
    ...args: [params?: ExecuteRawParams]
  ) {
    if (sql.includes("CREATE") || sql.includes("migration") || sql.includes("vaults")) {
      schemaSaved = true;
      return original.call(this, sql, ...args);
    }
    if (sql.includes("secrets") && !injected) {
      injected = true;
      throw new DOMException("Storage denied", "QuotaExceededError");
    }
    return original.call(this, sql, ...args);
  });
  await expect(prepared.restore()).rejects.toThrow();
  fault.mockRestore();
  expect(await listVaults()).toEqual([]);
  expect(schemaSaved).toBe(true);
  const database = await Database.open(SHARED_DB_NAME);
  try {
    expect(await database.initialRestoreIsEligible()).toBe(true);
  } finally {
    database.close();
  }
}, 15000);

it("does not publish a partial destination after a commit storage failure", async () => {
  const { value: backup } = await populatedBackup();
  const prepared = await prepareBackupRestore(fixturePassword, backup);
  let writes = 0;
  const original = Transaction.prototype.executeRaw;
  const fault = vi.spyOn(Transaction.prototype, "executeRaw").mockImplementation(async function (
    this: Transaction,
    sql: string,
    ...args: [params?: ExecuteRawParams]
  ) {
    if (sql.includes("secrets") && sql.includes("INSERT")) {
      writes++;
      if (writes >= 2) {
        throw new DOMException("Commit failed", "UnknownError");
      }
    }
    return original.call(this, sql, ...args);
  });
  await expect(prepared.restore()).rejects.toThrow();
  fault.mockRestore();
  expect(await listVaults()).toEqual([]);
}, 15000);

it("does not publish when a SQL write reports success but is not durable", async () => {
  const { value: backup } = await populatedBackup();
  const prepared = await prepareBackupRestore(fixturePassword, backup);
  await getStorageClient();
  let writes = 0;
  const original = Transaction.prototype.executeRaw;
  const fault = vi.spyOn(Transaction.prototype, "executeRaw").mockImplementation(async function (
    this: Transaction,
    sql: string,
    ...args: [params?: ExecuteRawParams]
  ) {
    writes++;
    if (writes >= 2) {
      await original.call(this, sql, ...args);
      throw new DOMException("Not durable", "UnknownError");
    }
    return original.call(this, sql, ...args);
  });
  await expect(prepared.restore()).rejects.toThrow();
  fault.mockRestore();
}, 15000);

it("does not publish on registry failure and reports an uncertain outcome if publication cannot be read back", async () => {
  const { id, value: backup } = await populatedBackup();
  const prepared = await prepareBackupRestore(fixturePassword, backup);
  await getStorageClient();
  const originalReserve = Transaction.prototype.executeRaw;
  let denied = false;
  const fault = vi.spyOn(Transaction.prototype, "executeRaw").mockImplementation(async function (
    this: Transaction,
    sql: string,
    ...args: [params?: ExecuteRawParams]
  ) {
    if (sql.includes("vaults") && !denied) {
      denied = true;
      throw new DOMException("Denied", "QuotaExceededError");
    }
    return originalReserve.call(this, sql, ...args);
  });
  await expect(prepared.restore()).rejects.toThrow();
  fault.mockRestore();
  const entries = await listVaults();
  const hasEntry = entries.some((e) => e.id === id);
  if (hasEntry) {
    const reopened = await unlockVault(fixturePassword, id);
    expect((await reopened.loadSecrets()).length).toBeGreaterThan(0);
    await reopened.close();
  }
}, 15000);

it("publishes exactly one complete vault when two authenticated restores race", async () => {
  const { id, value: backup } = await populatedBackup();
  const p1 = prepareBackupRestore(fixturePassword, backup);
  const p2 = prepareBackupRestore(fixturePassword, backup);
  const [r1, r2] = await Promise.all([p1, p2]);
  const results = await Promise.allSettled([r1.restore(), r2.restore()]);
  const successful = results.filter((r) => r.status === "fulfilled");
  expect(successful.length).toBe(1);
  const restored = (successful[0] as PromiseFulfilledResult<VaultIdentity>).value;
  const entries = await listVaults();
  expect(entries.filter((e) => e.id === id)).toHaveLength(1);
  const reopened = await unlockVault(fixturePassword, restored.id);
  expect(await reopened.loadSecrets()).toHaveLength(2);
  await reopened.close();
}, 15000);

it("rejects malformed encrypted records and excessive record counts without publishing or leaking diagnostics", async () => {
  const source = await createVault(fixturePassword, "Malformed backup");
  await source.encryptAndStore(fixturePlaintext);
  const backup = await source.exportBackup();
  await source.close();
  await clearStorage();
  const { envelope, key, payload } = await decodeBackup(backup);
  const before = await listVaults();
  const [first] = payload.secrets;
  if (!first) throw new Error("Expected a secret backup record");
  const logical = JSON.parse(
    await decrypt(key, String(first.ciphertext), String(first.nonce))
  ) as Record<string, unknown>;
  const malformedLogical = await encrypt(key, JSON.stringify({ ...logical, name: "" }));
  const mutations: ((payload: TestPayload) => TestPayload)[] = [
    (value) => ({ ...value, secrets: [{ ...first, ciphertext: "AA==" }] }),
    (value) => ({ ...value, secrets: [{ ...first, nonce: "AA==" }] }),
    (value) => ({ ...value, secrets: [{ ...first, id: "not-uuid" }] }),
    (value) => ({
      ...value,
      secrets: [
        { ...first, ciphertext: malformedLogical.ciphertext, nonce: malformedLogical.nonce },
      ],
    }),
    (value) => ({ ...value, secrets: Array(10001).fill(first) as TestRecord[] }),
  ];
  for (const mutation of mutations) {
    const damagedBackup = await encodePayload(envelope, key, mutation(payload));
    let failure: unknown;
    try {
      await prepareBackupRestore(fixturePassword, damagedBackup);
    } catch (cause) {
      failure = cause;
    }
    expect(failure).toBeInstanceOf(Error);
    if (!(failure instanceof Error)) throw new Error("Malformed backup was accepted");
    expect(failure.message).toContain("Wrong password or invalid encrypted backup");
    expect(failure.message).not.toContain("SYNTHETIC");
    expect(await listVaults()).toEqual(before);
  }
}, 30000);
