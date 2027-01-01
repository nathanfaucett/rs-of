import { app } from "$lib/app";

/** The identity a vault this User owns opens with, when no shared binding records another. */
export const LOCAL_IDENTITY_SUBJECT = "local";

export const OTHER_ACCOUNT_VAULT = "This vault belongs to another account.";
export const VAULT_ALREADY_BOUND = "This vault already belongs to another account or shared vault.";

/**
 * One shared vault this device joined. The binding is a device-local choice and it never
 * syncs: the shared vault synchronizes with its owner's Resource by Resource ID, because the
 * member has no creation key for it, and it opens with this User's own identity.
 */
export type SharedVaultBinding = {
  /** The owner's Storage Resource, which carries the shared vault's rows and its grant. */
  resourceId: string;
  vaultId: string;
  /** This User's own identity, which unwraps the protected key for this vault. */
  subject: string;
};

const settingKey = (databaseName: string) => `shared-vault:${databaseName}`;

/** Records how one local database binds to a shared Resource. */
export function recordSharedVault(
  databaseName: string,
  binding: SharedVaultBinding
): Promise<void> {
  return app.local.update(async (settings) => {
    const existing = await settings.get<SharedVaultBinding>(settingKey(databaseName));
    if (!existing) await settings.set(settingKey(databaseName), binding);
    else if (
      existing.resourceId !== binding.resourceId ||
      existing.subject !== binding.subject ||
      existing.vaultId !== binding.vaultId
    )
      throw new Error(VAULT_ALREADY_BOUND);
  });
}

/** The binding for one local database, or nothing when this User owns its vault. */
export function readSharedVaultBinding(
  databaseName: string
): Promise<SharedVaultBinding | undefined> {
  return app.local.get<SharedVaultBinding>(settingKey(databaseName));
}

/** Forgets the binding, so a deleted vault leaves no local record. */
export async function forgetSharedVault(databaseName: string): Promise<void> {
  await app.local.update((settings) => settings.delete(settingKey(databaseName)));
}
