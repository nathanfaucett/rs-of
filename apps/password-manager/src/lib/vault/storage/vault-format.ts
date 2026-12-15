import { Database, type HistoryRecord, type SqlValue } from "@ofsdk/sql";
import * as v from "valibot";
import { fromBase64, toBase64 } from "./crypto";

export const INVALID_BACKUP = "Invalid Password Manager backup.";

/** The owner's first vault keeps this database name, which is also its Storage creation key. */
export const PRIMARY_VAULT_DATABASE_NAME = "password-manager";
const VAULT_DATABASE_PREFIX = `${PRIMARY_VAULT_DATABASE_NAME}-vault-`;

export function vaultDatabaseName(vaultId: string): string {
  return `${VAULT_DATABASE_PREFIX}${vaultId}`;
}

export function isVaultDatabaseName(name: string): boolean {
  return name === PRIMARY_VAULT_DATABASE_NAME || name.startsWith(VAULT_DATABASE_PREFIX);
}

export const VAULT_SCHEMA = `
CREATE TABLE IF NOT EXISTS vaults (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  created_at TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'ready'
);
CREATE TABLE IF NOT EXISTS protected_vault_keys (
  id TEXT PRIMARY KEY,
  vault_id TEXT NOT NULL,
  ciphertext TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_protected_vault_keys_vault ON protected_vault_keys(vault_id);
CREATE TABLE IF NOT EXISTS lock_settings (
  vault_id TEXT PRIMARY KEY,
  ciphertext TEXT NOT NULL,
  nonce TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS secrets (
  id TEXT PRIMARY KEY,
  vault_id TEXT NOT NULL,
  ciphertext TEXT NOT NULL,
  nonce TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_secrets_vault ON secrets(vault_id);
CREATE TABLE IF NOT EXISTS folders (
  id TEXT PRIMARY KEY,
  vault_id TEXT NOT NULL,
  ciphertext TEXT NOT NULL,
  nonce TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_folders_vault ON folders(vault_id)
`;

const encryptedFields = {
  envelope: ["ciphertext", "nonce", "updated_at"],
  resolveBy: ["ciphertext", "nonce"],
};
const encryptedItem = {
  identity: "id",
  stable: ["vault_id", "created_at"],
  ...encryptedFields,
};
export const vaultHistoryRecords: HistoryRecord[] = [
  { table: "folders", ...encryptedItem },
  { table: "secrets", ...encryptedItem },
  { table: "lock_settings", identity: "vault_id", ...encryptedFields },
  {
    table: "vaults",
    identity: "id",
    stable: ["name", "created_at", "status"],
    envelope: ["name", "created_at", "status"],
  },
  {
    table: "protected_vault_keys",
    identity: "id",
    stable: ["vault_id"],
    envelope: ["ciphertext"],
  },
];

export function parseText(row: Record<string, SqlValue>, key: string): string {
  const cell = row[key];
  if (!cell || (cell.type !== "text" && cell.type !== "uuid")) {
    throw new Error(`Expected text/uuid for ${key}, got ${cell?.type}`);
  }
  return cell.value;
}

export const VaultRowSchema = v.strictObject({
  id: v.pipe(v.string(), v.uuid()),
  name: v.pipe(
    v.string(),
    v.nonEmpty(),
    v.check((name) => name === name.trim())
  ),
  createdAt: v.pipe(v.string(), v.isoTimestamp()),
  status: v.literal("ready"),
});

export type VaultRow = v.InferOutput<typeof VaultRowSchema>;

export function parseVaultRow(row: Record<string, SqlValue>): VaultRow {
  return v.parse(VaultRowSchema, {
    id: parseText(row, "id"),
    name: parseText(row, "name"),
    createdAt: parseText(row, "created_at"),
    status: parseText(row, "status"),
  });
}

function encryptedRowParsers(timestamp: v.GenericSchema<string>) {
  const shared = {
    vaultId: v.string(),
    ciphertext: v.pipe(v.string(), v.minLength(1)),
    nonce: v.pipe(v.string(), v.minLength(1)),
    updatedAt: timestamp,
  };
  const itemSchema = v.strictObject({ id: v.string(), ...shared, createdAt: timestamp });
  const lockSettingsSchema = v.strictObject(shared);
  const readEncrypted = (row: Record<string, SqlValue>) => ({
    vaultId: parseText(row, "vault_id"),
    ciphertext: parseText(row, "ciphertext"),
    nonce: parseText(row, "nonce"),
    updatedAt: parseText(row, "updated_at"),
  });
  return {
    parseItemRow(row: Record<string, SqlValue>) {
      return v.parse(itemSchema, {
        id: parseText(row, "id"),
        ...readEncrypted(row),
        createdAt: parseText(row, "created_at"),
      });
    },
    parseLockSettingsRow(row: Record<string, SqlValue>) {
      return v.parse(lockSettingsSchema, readEncrypted(row));
    },
  };
}

export type EncryptedRowParsers = ReturnType<typeof encryptedRowParsers>;
export const sharedEncryptedRows = encryptedRowParsers(v.pipe(v.string(), v.isoTimestamp()));

export function checkBackupVaultRow(row: {
  id: string;
  name: string;
  createdAt: string;
  status: string;
}): void {
  try {
    v.parse(VaultRowSchema, row);
  } catch {
    throw new Error(INVALID_BACKUP);
  }
}

export function dbParams(...values: string[]): Array<{ type: "text"; value: string }> {
  return values.map((value) => ({ type: "text", value }));
}

export function dbParam(value: string): { type: "text"; value: string } {
  return { type: "text", value };
}

function checkEnvelope({ ciphertext, nonce }: { ciphertext: string; nonce: string }) {
  try {
    if (fromBase64(ciphertext).byteLength < 16 || fromBase64(nonce).byteLength !== 12) {
      throw new Error(INVALID_BACKUP);
    }
  } catch {
    throw new Error(INVALID_BACKUP);
  }
}

/**
 * Check one exported encrypted row for shape only, with no decryption.
 * A tampered backup is refused before the restore writes anything.
 */
export function checkBackupRow(row: {
  vaultId: string;
  ciphertext: string;
  nonce: string;
  createdAt?: string;
  updatedAt?: string;
}): void {
  if (typeof row.vaultId !== "string" || !row.vaultId) throw new Error(INVALID_BACKUP);
  checkEnvelope(row);
  for (const timestamp of [row.createdAt, row.updatedAt]) {
    if (timestamp !== undefined && new Date(timestamp).toISOString() !== timestamp) {
      throw new Error(INVALID_BACKUP);
    }
  }
}

export function checkBackupProtectedVaultKey(row: { vaultId: string; ciphertext: string }): void {
  if (typeof row.vaultId !== "string" || !row.vaultId) throw new Error(INVALID_BACKUP);
  try {
    if (fromBase64(row.ciphertext).byteLength !== 256) throw new Error(INVALID_BACKUP);
  } catch {
    throw new Error(INVALID_BACKUP);
  }
}

export function parseProtectedVaultKey(row: Record<string, SqlValue>) {
  const id = v.parse(v.pipe(v.string(), v.uuid()), parseText(row, "id"));
  const vaultId = v.parse(v.pipe(v.string(), v.uuid()), parseText(row, "vault_id"));
  const ciphertext = parseText(row, "ciphertext");
  const bytes = fromBase64(ciphertext);
  if (bytes.byteLength !== 256 || toBase64(bytes) !== ciphertext) {
    throw new Error("Invalid protected vault key.");
  }
  return { id, vaultId, ciphertext };
}

async function validateVaultRows(database: Database): Promise<void> {
  const client = database.client();
  try {
    const vaults = await client.execute(
      "SELECT id, name, created_at, status FROM vaults",
      parseVaultRow
    );
    const ids = new Set(vaults.map(({ id }) => id));
    const protectedKeys = await client.execute(
      "SELECT id, vault_id, ciphertext FROM protected_vault_keys",
      parseProtectedVaultKey
    );
    const protectedIds = new Set(protectedKeys.map(({ vaultId }) => vaultId));
    if (
      vaults.some(({ id }) => !protectedIds.has(id)) ||
      protectedKeys.some(({ vaultId }) => !ids.has(vaultId))
    ) {
      throw new Error("Invalid Password Manager protected key rows.");
    }
    const checkRow = (row: { vaultId: string; ciphertext: string; nonce: string }) => {
      if (!ids.has(row.vaultId)) throw new Error("Encrypted row has no Password Manager vault.");
      checkEnvelope(row);
    };
    for (const table of ["secrets", "folders"]) {
      await client.execute(
        `SELECT id, vault_id, ciphertext, nonce, created_at, updated_at FROM ${table}`,
        (row) => checkRow(sharedEncryptedRows.parseItemRow(row))
      );
    }
    await client.execute(
      "SELECT vault_id, ciphertext, nonce, updated_at FROM lock_settings",
      (row) => checkRow(sharedEncryptedRows.parseLockSettingsRow(row))
    );
  } finally {
    client.close();
  }
}

export async function validateVaultDatabase(database: Database): Promise<void> {
  const reference = await Database.inMemory();
  const client = reference.client();
  try {
    await client.executeRaw(VAULT_SCHEMA);
    const checked = await database.stageHistory(reference, vaultHistoryRecords);
    checked.close();
  } finally {
    client.close();
    reference.close();
  }
  await validateVaultRows(database);
}
