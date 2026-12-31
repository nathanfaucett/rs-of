import { afterEach, expect, it } from "vitest";
import { clearStorage, getStorageClient, unlockVaultById } from "../../test/utils";
import { dbParams, parseProtectedVaultKey } from "./storage/vault-format";
import { createVault, listVaults } from "./vault";

afterEach(clearStorage);

it("refuses a protected key copied from another vault", async () => {
  const source = await createVault("master password", "Source");
  const target = await createVault("master password", "Target");
  const sourceId = source.id;
  const targetId = target.id;
  await source.close();
  await target.close();
  const identities = await listVaults();
  const sourceName = identities.find((vault) => vault.id === sourceId)?.databaseName;
  const targetName = identities.find((vault) => vault.id === targetId)?.databaseName;
  if (!sourceName || !targetName) throw new Error("Missing vault databases");

  const sourceClient = await getStorageClient(sourceName);
  let ciphertext: string;
  try {
    const rows = await sourceClient.client.execute(
      "SELECT id, vault_id, ciphertext FROM protected_vault_keys WHERE vault_id = ?",
      (row) => {
        expect(row["id"]?.type).toBe("uuid");
        return parseProtectedVaultKey(row);
      },
      dbParams(sourceId)
    );
    const row = rows[0];
    if (!row) throw new Error("Missing the source protected key row");
    ciphertext = row.ciphertext;
  } finally {
    sourceClient.close();
  }
  const targetClient = await getStorageClient(targetName);
  try {
    await targetClient.client.executeRaw(
      "DELETE FROM protected_vault_keys WHERE vault_id = ?",
      dbParams(targetId)
    );
    await targetClient.client.executeRaw(
      "INSERT INTO protected_vault_keys (vault_id, ciphertext) VALUES (?, ?)",
      dbParams(targetId, ciphertext)
    );
  } finally {
    targetClient.close();
  }

  await expect(unlockVaultById("master password", targetId)).rejects.toThrow(
    "No protected key for this User and vault."
  );
}, 20000);
