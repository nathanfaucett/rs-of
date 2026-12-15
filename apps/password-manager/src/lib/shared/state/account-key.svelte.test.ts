// @vitest-environment playwright

import { afterEach, expect, it, vi } from "vitest";
import { PRIMARY_VAULT_DATABASE_NAME } from "$lib/vault/storage/vault-format";
import { clearStorage } from "../../../test/utils";
import { vaultStateModule } from "./vault.svelte";

vi.mock("$app/navigation", () => ({ goto: vi.fn().mockResolvedValue(undefined) }));

const password = "account-key-coordinator-password";

afterEach(async () => {
  await vaultStateModule.lockVault();
  vaultStateModule.dispose();
  await clearStorage();
});

it("unlocks a new account envelope through the vault state coordinator", async () => {
  await vaultStateModule.createVault(password, "Coordinator account vault");
  const active = vaultStateModule.vaultData;
  if (!active) throw new Error("Expected the created vault to be unlocked");
  const identity = {
    id: active.vault.id,
    label: "Encrypted vault" as const,
    status: "ready" as const,
    databaseName: PRIMARY_VAULT_DATABASE_NAME,
  };

  await vaultStateModule.lockVault();
  await expect(vaultStateModule.unlockExistingVault("wrong-password", identity)).rejects.toThrow(
    "Wrong password"
  );
  expect(vaultStateModule.vaultData).toBeNull();

  await vaultStateModule.unlockExistingVault(password, identity);
  expect(vaultStateModule.vaultData?.vault.name).toBe("Coordinator account vault");
});
