import { type Client, Database, type DbValue } from "@ofsdk/sql";
import { vaultHistoryRecords } from "../history-records";
import { fromBase64 } from "./crypto";
import { parseText, parseVaultRow, sharedEncryptedRows, VAULT_SCHEMA } from "./schema";

function checkEnvelope({ ciphertext, nonce }: { ciphertext: string; nonce: string }) {
  if (fromBase64(ciphertext).byteLength < 16 || fromBase64(nonce).byteLength !== 12)
    throw new Error("Invalid Password Manager encryption envelope.");
}

async function validateVaultRows(database: Database) {
  const client = database.client();
  try {
    // Use the selector and shared item readers' projections and parsers, including on empty tables.
    const vaults = await client.execute(
      "SELECT id, name, salt, iv, created_at, authentication, status FROM vaults",
      (row) => {
        const vault = parseVaultRow(row);
        if (
          parseText(row, "status") !== "ready" ||
          fromBase64(vault.salt).byteLength !== 16 ||
          fromBase64(vault.iv).byteLength !== 12
        )
          throw new Error("Invalid Password Manager vault metadata.");
        if (!vault.authentication)
          throw new Error("Missing Password Manager vault authentication.");
        const proof = JSON.parse(vault.authentication);
        if (
          proof?.version !== 1 ||
          typeof proof.ciphertext !== "string" ||
          typeof proof.nonce !== "string"
        )
          throw new Error("Invalid Password Manager vault authentication envelope.");
        checkEnvelope(proof);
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

async function catalogRows(client: Client, sql: string): Promise<DbValue[][]> {
  const [result] = await client.executeRaw(sql);
  return result?.rows ?? [];
}

async function vaultCatalog(client: Client) {
  const tables = await catalogRows(client, "SELECT DISTINCT name FROM tables ORDER BY name");
  const fields = await catalogRows(
    client,
    "SELECT DISTINCT table, name, type, default, primary_key, position FROM table_fields ORDER BY table, position"
  );
  const indices = await catalogRows(
    client,
    "SELECT DISTINCT name, table, unique FROM indices ORDER BY name"
  );
  const indexFields = await catalogRows(
    client,
    "SELECT DISTINCT index_id, position, column FROM index_fields ORDER BY index_id, position"
  );
  const indexGroups = new Map<string, DbValue[][]>();
  for (const row of indexFields) {
    const key = JSON.stringify(row[0]);
    const group = indexGroups.get(key) ?? [];
    group.push(row.slice(1));
    indexGroups.set(key, group);
  }
  return {
    tables,
    fields,
    indices,
    indexFields: [...indexGroups.values()].map((group) => JSON.stringify(group)).sort(),
  };
}

export async function validateVaultSchema(database: Database) {
  const reference = await Database.inMemory();
  const referenceClient = reference.client();
  const client = database.client();
  try {
    await referenceClient.executeRaw(VAULT_SCHEMA);
    const [actual, expected] = [await vaultCatalog(client), await vaultCatalog(referenceClient)];
    if (JSON.stringify(actual) !== JSON.stringify(expected))
      throw new Error("Unsupported Password Manager vault schema.");
  } finally {
    client.close();
    referenceClient.close();
    reference.close();
  }
}

export async function validateVaultDatabase(database: Database) {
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
