import type { LocalSettingsTransaction } from "@ofsdk/sdk";
import { app } from "$lib/app";
import { VAULT_ALREADY_BOUND } from "./local-shared-vaults";
import { vaultDatabaseName } from "./vault-format";

export type AccountVault = {
  subject: string;
  remoteName: string;
  resourceId?: string;
};

const settingKey = (databaseName: string) => `owned-vault:${databaseName}`;

export function accountVault(databaseName: string): Promise<AccountVault | undefined> {
  return app.local.get<AccountVault>(settingKey(databaseName));
}

async function claim(
  settings: LocalSettingsTransaction,
  databaseName: string,
  binding: AccountVault
) {
  const existing = await settings.get<AccountVault>(settingKey(databaseName));
  if (
    existing &&
    (existing.subject !== binding.subject ||
      existing.remoteName !== binding.remoteName ||
      (existing.resourceId && existing.resourceId !== binding.resourceId))
  ) {
    throw new Error(VAULT_ALREADY_BOUND);
  }
  await settings.set(settingKey(databaseName), binding);
}

export function bindAccountVault(databaseName: string, binding: AccountVault): Promise<void> {
  return app.local.update((settings) => claim(settings, databaseName, binding));
}

export async function restoreAccountVault(
  subject: string,
  remoteName: string,
  resourceId: string,
  localNames: Set<string>
): Promise<string> {
  const name = await app.local.update(async (settings) => {
    let existing: string | undefined;
    for (const local of localNames) {
      const binding = await settings.get<AccountVault>(settingKey(local));
      if (
        binding?.subject === subject &&
        binding.remoteName === remoteName &&
        (!binding.resourceId || binding.resourceId === resourceId)
      ) {
        existing = local;
        break;
      }
    }
    // A different account or an unlinked local vault can already use the remote name.
    const selected =
      existing ?? (localNames.has(remoteName) ? vaultDatabaseName(resourceId) : remoteName);
    await claim(settings, selected, { subject, remoteName, resourceId });
    return selected;
  });
  localNames.add(name);
  return name;
}

export async function forgetAccountVault(databaseName: string): Promise<void> {
  await app.local.update((settings) => settings.delete(settingKey(databaseName)));
}
