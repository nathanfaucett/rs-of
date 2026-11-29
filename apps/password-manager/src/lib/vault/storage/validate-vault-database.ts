import { Database } from "@ofsdk/sql";
import { vaultHistoryRecords } from "../history-records";
import { fromBase64 } from "./crypto";
import { MIGRATIONS, parseInteger, parseText, parseVaultRow, sharedEncryptedRows } from "./schema";

function checkEnvelope({ ciphertext, nonce }: { ciphertext: string; nonce: string }) {
  if (fromBase64(ciphertext).byteLength < 16 || fromBase64(nonce).byteLength !== 12)
    throw new Error("Invalid Password Manager encryption envelope.");
}

async function validateVaultRows(database: Database) {
  const client = database.client();
  try {
    // Use the selector and shared item readers' projections and parsers, including on empty tables.
    const vaults = await client.execute(
      "SELECT id, name, salt, iv, created_at, authentication, status, migrated FROM vaults",
      (row) => {
        const vault = parseVaultRow(row);
        const migrated = parseInteger(row, "migrated");
        if (
          parseText(row, "status") !== "ready" ||
          (migrated !== 0 && migrated !== 1) ||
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

export async function validateVaultDatabase(database: Database) {
  const reference = await Database.inMemory();
  const client = reference.client();
  try {
    await client.migrate(MIGRATIONS);
    // Compare active snapshot schemas and the supported ledger, without publishing the result.
    const checked = await database.stageHistory(reference, vaultHistoryRecords);
    checked.close();
  } finally {
    client.close();
    reference.close();
  }
  await validateVaultRows(database);
}
