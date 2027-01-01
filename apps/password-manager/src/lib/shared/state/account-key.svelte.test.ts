// @vitest-environment playwright

import { afterEach, expect, it, vi } from "vitest";
import { PRIMARY_VAULT_DATABASE_NAME } from "$lib/vault/storage/vault-format";
import { clearStorage } from "../../../test/utils";
import { vaultStateModule } from "./vault.svelte";

async function unlockTestVault(
  password: string,
  identity: Parameters<typeof vaultStateModule.selectVault>[0]
) {
  if (!vaultStateModule.profileUnlocked) await vaultStateModule.unlockProfile(password);
  await vaultStateModule.selectVault(identity);
}

vi.mock("$app/navigation", () => ({ goto: vi.fn().mockResolvedValue(undefined) }));

const password = "account-key-coordinator-password";

afterEach(async () => {
  await vaultStateModule.lockVault();
  vaultStateModule.dispose();
  await clearStorage();
});

it("unlocks a new account envelope through the vault state coordinator", async () => {
  await clearStorage();
  await vaultStateModule.setupMasterPassword(password);
  await vaultStateModule.createVault("Coordinator account vault");
  const active = vaultStateModule.vaultData;
  if (!active) throw new Error("Expected the created vault to be unlocked");
  const identity = {
    id: active.vault.id,
    label: "Encrypted vault" as const,
    status: "ready" as const,
    databaseName: PRIMARY_VAULT_DATABASE_NAME,
  };

  await vaultStateModule.lockVault();
  await expect(unlockTestVault("wrong-password", identity)).rejects.toThrow(
    "Wrong master password"
  );
  expect(vaultStateModule.vaultData).toBeNull();

  await unlockTestVault(password, identity);
  expect(vaultStateModule.vaultData?.vault.name).toBe("Coordinator account vault");
});
