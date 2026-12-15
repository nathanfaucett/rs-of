import { afterEach, expect, it } from "vitest";
import { clearStorage, getStorageClient } from "../../test/utils";
import { dbParams } from "./storage/vault-format";
import { createVault, unlockVault } from "./vault";

afterEach(clearStorage);

it("refuses a protected key copied from another vault", async () => {
  const source = await createVault("master password", "Source");
  const target = await createVault("master password", "Target");
  await source.close();
  await target.close();
  const { client, close } = await getStorageClient();
  try {
    await client.executeRaw(
      "DELETE FROM protected_vault_keys WHERE vault_id = ?",
      dbParams(target.id)
    );
    await client.executeRaw(
      "UPDATE protected_vault_keys SET vault_id = ? WHERE vault_id = ?",
      dbParams(target.id, source.id)
    );
  } finally {
    close();
  }
  await expect(unlockVault("master password", target.id)).rejects.toThrow("No protected key");
});
