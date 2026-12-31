import {
  Database,
  type HistoryRecord,
  MigrationError,
  type MigrationFiles,
  SqlError,
  type SqlValue,
} from "@ofsdk/sql";
import * as v from "valibot";
import { app } from "$lib/app";
import { fromBase64, toBase64 } from "./crypto";

/** The owner's first vault keeps this database name, which is also its Storage creation key. */
export const PRIMARY_VAULT_DATABASE_NAME = app.name("vault");
const UNSUPPORTED_MESSAGE =
  "Unsupported Password Manager data format. Keep your data. To start over, reset Password Manager site data or use a new browser profile.";

export function vaultDatabaseName(vaultId: string): string {
  return app.name("vault", vaultId);
}

export function isVaultDatabaseName(name: string): boolean {
  return name === PRIMARY_VAULT_DATABASE_NAME || name.startsWith(`${PRIMARY_VAULT_DATABASE_NAME}.`);
}

export const vaultMigrations = import.meta.glob<string>("./migrations/*.sql", {
  query: "?raw",
  import: "default",
  eager: true,
});

const MAX_READ_ATTEMPTS = 16;

/** SQL fails a read with a storage error when another commit lands during it. */
export async function retryRead<T>(read: () => Promise<T>): Promise<T> {
  for (let attempt = 1; ; attempt++) {
    try {
      return await read();
    } catch (cause) {
      const transient = cause instanceof SqlError && cause.kind === "storage";
      if (!transient || attempt === MAX_READ_ATTEMPTS) throw cause;
    }
  }
}

/** Execute rejects tables that no migration recorded, such as a retired format. */
function isUnsupportedHistory({ kind, phase }: MigrationError): boolean {
  return (
    (phase === "History" && kind === "validation") || (phase === "Execute" && kind === "rejected")
  );
}

/** An unused database stays empty, because only an empty database can receive a restore. */
async function migrateUsedDatabase(database: Database, migrations: MigrationFiles): Promise<void> {
  if (await database.initialRestoreIsEligible()) return;
  const client = database.client();
  try {
    await client.migrate(migrations);
  } finally {
    client.close();
  }
}

export async function openMigratedDatabase(
  name: string,
  migrations: MigrationFiles
): Promise<Database> {
  const database = await Database.open(name);
  try {
    await retryRead(() => migrateUsedDatabase(database, migrations));
    return database;
  } catch (cause) {
    database.close();
    if (cause instanceof MigrationError && isUnsupportedHistory(cause)) {
      throw new Error(UNSUPPORTED_MESSAGE, { cause });
    }
    throw cause;
  }
}

const encryptedFields = {
  envelope: ["ciphertext", "nonce", "updated_at"],
  resolveBy: ["ciphertext", "nonce"],
};
const encryptedItem = {
  identity: "id",
  stable: ["vault_id", "created_at"],
  ...encryptedFields,
};
export const migrationHistoryRecord: HistoryRecord = {
  table: "_ofdb_migrations",
  identity: "id",
  envelope: ["version", "description", "fingerprint", "execution_time"],
};
export const vaultHistoryRecords: HistoryRecord[] = [
  { table: "folders", ...encryptedItem },
  { table: "secrets", ...encryptedItem },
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
  migrationHistoryRecord,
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
      if (fromBase64(row.ciphertext).byteLength < 16 || fromBase64(row.nonce).byteLength !== 12) {
        throw new Error("Invalid Password Manager encrypted row.");
      }
    };
    for (const table of ["secrets", "folders"]) {
      await client.execute(
        `SELECT id, vault_id, ciphertext, nonce, created_at, updated_at FROM ${table}`,
        (row) => checkRow(sharedEncryptedRows.parseItemRow(row))
      );
    }
  } finally {
    client.close();
  }
}

/** Checks a private stage against a database that ran the same files. */
export async function validateMigratedDatabase(
  stage: Database,
  migrations: MigrationFiles,
  records: readonly HistoryRecord[]
): Promise<void> {
  const reference = await Database.inMemory();
  const stageClient = stage.client();
  const referenceClient = reference.client();
  try {
    // Rejects history that does not match the files.
    await stageClient.migrate(migrations);
    await referenceClient.migrate(migrations);
    const checked = await stage.stageHistory(reference, records);
    checked.close();
  } finally {
    stageClient.close();
    referenceClient.close();
    reference.close();
  }
}

export async function validateVaultDatabase(database: Database): Promise<void> {
  await validateMigratedDatabase(database, vaultMigrations, vaultHistoryRecords);
  await validateVaultRows(database);
}
