import { Database, type HistoryRecord, type SqlValue } from "@ofsdk/sql";
import * as v from "valibot";
import { fromBase64, parseAccountKeyEnvelope, validateAccountKeyEnvelope } from "./crypto";

export const VAULT_DATABASE_NAME = "password-manager";

export const VAULT_SCHEMA = `
CREATE TABLE IF NOT EXISTS vaults (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  salt TEXT NOT NULL,        -- base64, 16 bytes
  iv TEXT NOT NULL,          -- base64, 12 bytes
  created_at TEXT NOT NULL,
  authentication TEXT NOT NULL,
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
    stable: ["name", "salt", "iv", "created_at", "authentication", "status"],
    envelope: ["salt", "iv", "created_at", "authentication"],
  },
];

export function parseText(row: Record<string, SqlValue>, key: string): string {
  const cell = row[key];
  if (!cell || (cell.type !== "text" && cell.type !== "uuid")) {
    throw new Error(`Expected text/uuid for ${key}, got ${cell?.type}`);
  }
  return cell.value;
}

export function parseOptionalText(row: Record<string, SqlValue>, key: string): string | null {
  const cell = row[key];
  if (!cell || cell.type === "null") return null;
  if (cell.type !== "text" && cell.type !== "uuid") {
    throw new Error(`Expected text/uuid/null for ${key}, got ${cell?.type}`);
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
  salt: v.pipe(v.string(), v.minLength(1)),
  iv: v.pipe(v.string(), v.minLength(1)),
  createdAt: v.pipe(v.string(), v.isoTimestamp()),
  authentication: v.pipe(v.string(), v.minLength(1)),
  status: v.literal("ready"),
});

export type VaultRow = v.InferOutput<typeof VaultRowSchema>;

export function parseVaultRow(row: Record<string, SqlValue>): VaultRow {
  return v.parse(VaultRowSchema, {
    id: parseText(row, "id"),
    name: parseText(row, "name"),
    salt: parseText(row, "salt"),
    iv: parseText(row, "iv"),
    createdAt: parseText(row, "created_at"),
    authentication: parseText(row, "authentication"),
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

export function dbParams(...values: string[]): Array<{ type: "text"; value: string }> {
  return values.map((value) => ({ type: "text", value }));
}

export function dbParam(value: string): { type: "text"; value: string } {
  return { type: "text", value };
}

function checkEnvelope({ ciphertext, nonce }: { ciphertext: string; nonce: string }) {
  try {
    if (fromBase64(ciphertext).byteLength < 16 || fromBase64(nonce).byteLength !== 12) {
      throw new Error("Invalid Password Manager encryption envelope.");
    }
  } catch {
    throw new Error("Invalid Password Manager encryption envelope.");
  }
}

export async function validateVaultAccountKeyEnvelopes(database: Database): Promise<void> {
  const client = database.client();
  try {
    const vaults = await client.execute("SELECT salt, authentication FROM vaults", (row) => ({
      salt: parseText(row, "salt"),
      authentication: parseText(row, "authentication"),
    }));
    for (const { salt, authentication } of vaults) {
      let proof: unknown;
      try {
        proof = JSON.parse(authentication);
      } catch {
        throw new Error("Invalid Password Manager vault authentication.");
      }
      const accountKeyEnvelope =
        proof && typeof proof === "object"
          ? (proof as { accountKeyEnvelope?: unknown }).accountKeyEnvelope
          : undefined;
      const envelope = parseAccountKeyEnvelope(accountKeyEnvelope, salt);
      if (!envelope) {
        throw new Error(
          "Unsupported Password Manager vault format. Keep the vault and backup; this app does not migrate older formats."
        );
      }
      await validateAccountKeyEnvelope(envelope);
    }
  } finally {
    client.close();
  }
}

async function validateVaultRows(database: Database): Promise<void> {
  const client = database.client();
  try {
    const vaults = await client.execute(
      "SELECT id, name, salt, iv, created_at, authentication, status FROM vaults",
      (row) => {
        const vault = parseVaultRow(row);
        if (fromBase64(vault.salt).byteLength !== 16 || fromBase64(vault.iv).byteLength !== 12) {
          throw new Error("Invalid Password Manager vault metadata.");
        }
        const proof = JSON.parse(vault.authentication);
        if (
          proof?.version !== 2 ||
          typeof proof.ciphertext !== "string" ||
          typeof proof.nonce !== "string"
        ) {
          throw new Error("Invalid Password Manager vault authentication envelope.");
        }
        checkEnvelope(proof);
        parseAccountKeyEnvelope(proof.accountKeyEnvelope, vault.salt);
        return vault.id;
      }
    );
    const ids = new Set(vaults);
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
  await validateVaultAccountKeyEnvelopes(database);
  await validateVaultRows(database);
}
