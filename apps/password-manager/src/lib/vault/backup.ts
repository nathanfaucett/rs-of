import type { SqlValue } from "@ofsdk/sql";
import {
  checkIdentityPassword,
  checkUserIdentityRecord,
  readUserIdentity,
  type UserIdentityRecord,
  writeUserIdentity,
} from "../user-identity";
import type { VaultHandle } from "./encrypted-vault";
import { PBKDF2_ITERATIONS } from "./storage/crypto";
import { localVaultDatabaseNames } from "./storage/local-databases";
import { openVaultDatabase } from "./storage/shared-database";
import type { VaultIdentity } from "./storage/VaultRegistry";
import {
  checkBackupProtectedVaultKey,
  checkBackupRow,
  checkBackupVaultRow,
  INVALID_BACKUP,
  parseProtectedVaultKey,
  VAULT_SCHEMA,
  vaultDatabaseName,
} from "./storage/vault-format";

export const BACKUP_MAX_BYTES = 16 * 1024 * 1024;
export const OLD_BACKUP =
  "This backup does not carry the User identity and the protected vault key. Keep the file and use a backup made by the current Password Manager. There is no migration.";

export interface BackupRestore {
  readonly id: string;
  readonly label: string;
  readonly recordCount: number;
  restore(): Promise<VaultIdentity>;
}

interface BackupRow {
  id: string;
  vaultId: string;
  ciphertext: string;
  nonce: string;
  createdAt: string;
  updatedAt: string;
}

interface BackupPayload {
  vault: { id: string; name: string; createdAt: string; status: string };
  identity: UserIdentityRecord;
  protectedKey: { id: string; vaultId: string; ciphertext: string };
  secrets: BackupRow[];
  folders: BackupRow[];
  lockSettings?: BackupRow;
}

function readText(value: unknown): string {
  if (typeof value !== "string" || !value) throw new Error(INVALID_BACKUP);
  return value;
}

function readTimestamp(value: unknown): string {
  const timestamp = readText(value);
  if (new Date(timestamp).toISOString() !== timestamp) throw new Error(INVALID_BACKUP);
  return timestamp;
}

function readRow(value: unknown): BackupRow {
  if (typeof value !== "object" || value === null) throw new Error(INVALID_BACKUP);
  const row = value as Record<string, unknown>;
  return {
    id: readText(row["id"]),
    vaultId: readText(row["vaultId"]),
    ciphertext: readText(row["ciphertext"]),
    nonce: readText(row["nonce"]),
    createdAt: readTimestamp(row["createdAt"]),
    updatedAt: readTimestamp(row["updatedAt"]),
  };
}

function readRows(value: unknown): BackupRow[] {
  if (!Array.isArray(value)) throw new Error(INVALID_BACKUP);
  return value.map(readRow);
}

function parsePayload(backup: string): BackupPayload {
  let parsed: unknown;
  try {
    parsed = JSON.parse(backup);
  } catch {
    throw new Error(OLD_BACKUP);
  }
  if (typeof parsed !== "object" || parsed === null) throw new Error(INVALID_BACKUP);
  const payload = parsed as Record<string, unknown>;
  if (!payload["vault"] || !payload["identity"] || !payload["protectedKey"]) {
    throw new Error(OLD_BACKUP);
  }

  const vault = payload["vault"] as Record<string, unknown>;
  const identity = payload["identity"] as Record<string, unknown>;
  const protectedKey = payload["protectedKey"] as Record<string, unknown>;
  const vaultId = readText(vault["id"]);
  checkBackupVaultRow({
    id: vaultId,
    name: readText(vault["name"]),
    createdAt: readTimestamp(vault["createdAt"]),
    status: readText(vault["status"]),
  });
  checkBackupProtectedVaultKey({
    vaultId: readText(protectedKey["vaultId"]),
    ciphertext: readText(protectedKey["ciphertext"]),
  });
  if (protectedKey["vaultId"] !== vaultId) throw new Error(INVALID_BACKUP);

  const record: UserIdentityRecord = {
    subject: readText(identity["subject"]),
    salt: readText(identity["salt"]),
    algorithm: "PBKDF2-SHA-512",
    iterations: PBKDF2_ITERATIONS,
    publicKey: readText(identity["publicKey"]),
    ciphertext: readText(identity["ciphertext"]),
    nonce: readText(identity["nonce"]),
    createdAt: readTimestamp(identity["createdAt"]),
  };
  if (identity["iterations"] !== PBKDF2_ITERATIONS) throw new Error(INVALID_BACKUP);

  const secrets = readRows(payload["secrets"]);
  const folders = readRows(payload["folders"]);
  const lockSettings = payload["lockSettings"] ? readRow(payload["lockSettings"]) : undefined;
  for (const row of [...secrets, ...folders, ...(lockSettings ? [lockSettings] : [])]) {
    if (row.vaultId !== vaultId) throw new Error(INVALID_BACKUP);
    checkBackupRow(row);
  }

  return {
    vault: {
      id: vaultId,
      name: readText(vault["name"]),
      createdAt: readTimestamp(vault["createdAt"]),
      status: readText(vault["status"]),
    },
    identity: record,
    protectedKey: {
      id: readText(protectedKey["id"]),
      vaultId: readText(protectedKey["vaultId"]),
      ciphertext: readText(protectedKey["ciphertext"]),
    },
    secrets,
    folders,
    lockSettings,
  };
}

function text(value: string): SqlValue {
  return { type: "text", value };
}

function readCell(row: Record<string, SqlValue>, column: string): string {
  const cell = row[column];
  if (!cell || (cell.type !== "text" && cell.type !== "uuid")) {
    throw new Error(INVALID_BACKUP);
  }
  return cell.value;
}

/** Every local vault identity, so a restore never overwrites a local vault. */
async function localVaultIds(): Promise<string[]> {
  const ids: string[] = [];
  for (const databaseName of await localVaultDatabaseNames()) {
    const database = await openVaultDatabase(databaseName);
    try {
      if (!(await database.isSchemaInitialized(VAULT_SCHEMA))) continue;
      const client = database.client();
      try {
        ids.push(...(await client.execute("SELECT id FROM vaults", (row) => readCell(row, "id"))));
      } finally {
        client.close();
      }
    } finally {
      database.close();
    }
  }
  return ids;
}

/**
 * Validate an encrypted backup and the export password before the restore writes anything.
 * The protected key row and the identity record are checked for shape, and the password
 * must decrypt the exported identity private key.
 */
export async function prepareBackupRestore(
  password: string,
  backup: string
): Promise<BackupRestore> {
  if (backup.length > BACKUP_MAX_BYTES) throw new Error(OLD_BACKUP);
  const payload = parsePayload(backup);
  const localIds = await localVaultIds();
  if (localIds.includes(payload.vault.id)) {
    throw new Error("This vault ID already exists on this device. Do not restore over it.");
  }
  if (localIds.length > 0) {
    throw new Error(
      "This profile already holds a vault. Restore in a clean browser profile, or unlock the existing vault."
    );
  }
  await checkUserIdentityRecord(payload.identity);
  await checkIdentityPassword(payload.identity, password);

  return {
    id: payload.vault.id,
    label: payload.vault.name,
    recordCount: payload.secrets.length + payload.folders.length + (payload.lockSettings ? 1 : 0),
    async restore(): Promise<VaultIdentity> {
      await writeUserIdentity(payload.identity);
      const databaseName = vaultDatabaseName(payload.vault.id);
      const database = await openVaultDatabase(databaseName);
      const client = database.client();
      try {
        await database.withSchemaTransaction(VAULT_SCHEMA, async (transaction) => {
          await transaction.executeRaw(
            "INSERT INTO vaults (id, name, created_at, status) VALUES (?, ?, ?, ?)",
            [
              text(payload.vault.id),
              text(payload.vault.name),
              text(payload.vault.createdAt),
              text(payload.vault.status),
            ]
          );
          await transaction.executeRaw(
            "INSERT INTO protected_vault_keys (id, vault_id, ciphertext) VALUES (?, ?, ?)",
            [
              text(payload.protectedKey.id),
              text(payload.protectedKey.vaultId),
              text(payload.protectedKey.ciphertext),
            ]
          );
          for (const table of ["secrets", "folders"] as const) {
            for (const row of payload[table]) {
              await transaction.executeRaw(
                `INSERT INTO ${table} (id, vault_id, ciphertext, nonce, created_at, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?)`,
                [
                  text(row.id),
                  text(row.vaultId),
                  text(row.ciphertext),
                  text(row.nonce),
                  text(row.createdAt),
                  text(row.updatedAt),
                ]
              );
            }
          }
          const lock = payload.lockSettings;
          if (lock) {
            await transaction.executeRaw(
              `INSERT INTO lock_settings (vault_id, ciphertext, nonce, updated_at)
               VALUES (?, ?, ?, ?)`,
              [text(lock.vaultId), text(lock.ciphertext), text(lock.nonce), text(lock.updatedAt)]
            );
          }
        });
      } finally {
        client.close();
        database.close();
      }
      return {
        id: payload.vault.id,
        label: payload.vault.name,
        status: "ready",
        databaseName,
        // The exported identity record names the identity this vault opens with.
        subject: payload.identity.subject,
      };
    },
  };
}

/** Export the unlocked vault with the exporting User's identity and protected key row. */
export async function exportVaultBackup(vault: VaultHandle): Promise<string> {
  const identity = await readUserIdentity(vault.subject);
  if (!identity) throw new Error("This vault has no User identity to export.");
  const { id, storage } = vault;
  const [meta] = await storage.read(
    "SELECT id, name, created_at, status FROM vaults WHERE id = ?",
    storage.parseMeta,
    [id]
  );
  if (!meta) throw new Error("This vault has no metadata to export.");
  const [protectedKey] = await storage.read(
    "SELECT id, vault_id, ciphertext FROM protected_vault_keys WHERE vault_id = ?",
    parseProtectedVaultKey,
    [id]
  );
  if (!protectedKey) throw new Error("This vault has no protected key row to export.");
  const readRows = (table: string) =>
    storage.read(
      `SELECT id, vault_id, ciphertext, nonce, created_at, updated_at FROM ${table}
       WHERE vault_id = ? ORDER BY id`,
      (row) => ({
        id: readCell(row, "id"),
        vaultId: readCell(row, "vault_id"),
        ciphertext: readCell(row, "ciphertext"),
        nonce: readCell(row, "nonce"),
        createdAt: readCell(row, "created_at"),
        updatedAt: readCell(row, "updated_at"),
      }),
      [id]
    );
  const [lockSettings] = await storage.read(
    `SELECT vault_id, ciphertext, nonce, updated_at FROM lock_settings WHERE vault_id = ?`,
    (row) => ({
      id: crypto.randomUUID(),
      vaultId: readCell(row, "vault_id"),
      ciphertext: readCell(row, "ciphertext"),
      nonce: readCell(row, "nonce"),
      createdAt: readCell(row, "updated_at"),
      updatedAt: readCell(row, "updated_at"),
    }),
    [id]
  );
  const backup = JSON.stringify({
    vault: meta,
    identity: identity.record,
    protectedKey,
    secrets: await readRows("secrets"),
    folders: await readRows("folders"),
    ...(lockSettings ? { lockSettings } : {}),
  });
  if (backup.length > BACKUP_MAX_BYTES) {
    throw new Error("This backup is larger than 16 MiB. Keep the vault on this device.");
  }
  return backup;
}
