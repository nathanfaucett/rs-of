import type { DbValue } from "@ofsdk/sql";
import * as v from "valibot";

/** Complete current schema for the shared Password Manager database. */
export const VAULT_SCHEMA = `
CREATE TABLE IF NOT EXISTS vaults (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  salt TEXT NOT NULL,        -- base64, 16 bytes
  iv TEXT NOT NULL,          -- base64, 12 bytes
  created_at TEXT NOT NULL,
  authentication TEXT,       -- JSON { version, ciphertext, nonce }
  status TEXT NOT NULL DEFAULT 'ready'
);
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

/**
 * Valibot schemas for typed execute() parsers.
 * Each maps a row from the corresponding table.
 */

// Helper to parse tagged DbValue from Row
export function parseText(row: Record<string, DbValue>, key: string): string {
  const cell = row[key];
  if (!cell || (cell.type !== "text" && cell.type !== "uuid")) {
    throw new Error(`Expected text/uuid for ${key}, got ${cell?.type}`);
  }
  return cell.value;
}

export function parseOptionalText(row: Record<string, DbValue>, key: string): string | null {
  const cell = row[key];
  if (!cell || cell.type === "null") return null;
  if (cell.type !== "text" && cell.type !== "uuid") {
    throw new Error(`Expected text/uuid/null for ${key}, got ${cell?.type}`);
  }
  return cell.value;
}

/**
 * Vault row from vaults table
 */
export const VaultRowSchema = v.object({
  id: v.pipe(v.string(), v.uuid()),
  name: v.pipe(v.string(), v.minLength(1)),
  salt: v.pipe(v.string(), v.minLength(1)),
  iv: v.pipe(v.string(), v.minLength(1)),
  createdAt: v.pipe(v.string(), v.isoTimestamp()),
  authentication: v.nullish(v.pipe(v.string(), v.minLength(1))),
  status: v.literal("ready"),
});

export type VaultRow = v.InferOutput<typeof VaultRowSchema>;

export function parseVaultRow(row: Record<string, DbValue>): VaultRow {
  return v.parse(VaultRowSchema, {
    id: parseText(row, "id"),
    name: parseText(row, "name"),
    salt: parseText(row, "salt"),
    iv: parseText(row, "iv"),
    createdAt: parseText(row, "created_at"),
    authentication: parseOptionalText(row, "authentication"),
    status: "ready",
  });
}

function encryptedRowParsers(timestamp: v.GenericSchema<string>) {
  const shared = {
    vaultId: v.string(),
    ciphertext: v.pipe(v.string(), v.minLength(1)),
    nonce: v.pipe(v.string(), v.minLength(1)),
    updatedAt: timestamp,
  };
  const itemSchema = v.object({ id: v.string(), ...shared, createdAt: timestamp });
  const lockSettingsSchema = v.object(shared);
  const readEncrypted = (row: Record<string, DbValue>) => ({
    vaultId: parseText(row, "vault_id"),
    ciphertext: parseText(row, "ciphertext"),
    nonce: parseText(row, "nonce"),
    updatedAt: parseText(row, "updated_at"),
  });
  return {
    parseItemRow(row: Record<string, DbValue>) {
      return v.parse(itemSchema, {
        id: parseText(row, "id"),
        ...readEncrypted(row),
        createdAt: parseText(row, "created_at"),
      });
    },
    parseLockSettingsRow(row: Record<string, DbValue>) {
      return v.parse(lockSettingsSchema, readEncrypted(row));
    },
  };
}

export type EncryptedRowParsers = ReturnType<typeof encryptedRowParsers>;
const isoTimestamp = v.pipe(v.string(), v.isoTimestamp());
export const sharedEncryptedRows = encryptedRowParsers(isoTimestamp);
/**
 * Helper to create DbValue parameter arrays for execute()
 */
export function dbParams(...values: string[]): Array<{ type: "text"; value: string }> {
  return values.map((value) => ({ type: "text", value }));
}

export function dbParam(value: string): { type: "text"; value: string } {
  return { type: "text", value };
}
