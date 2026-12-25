import { vaultDatabaseName } from "./vault-format";

const prefix = "password-manager:owned-vault:";

export type AccountVault = {
  subject: string;
  remoteName: string;
  resourceId?: string;
};

export function accountVault(databaseName: string): AccountVault | undefined {
  if (typeof localStorage === "undefined") return;
  const value = localStorage.getItem(prefix + databaseName);
  return value ? JSON.parse(value) : undefined;
}

export function bindAccountVault(databaseName: string, binding: AccountVault) {
  const existing = accountVault(databaseName);
  if (
    existing &&
    (existing.subject !== binding.subject ||
      existing.remoteName !== binding.remoteName ||
      (existing.resourceId && existing.resourceId !== binding.resourceId))
  ) {
    throw new Error("This vault already belongs to another account or Resource.");
  }
  localStorage.setItem(prefix + databaseName, JSON.stringify(binding));
}

export function restoreAccountVault(
  subject: string,
  remoteName: string,
  resourceId: string,
  localNames: Set<string>
): string {
  const existing = [...localNames].find((name) => {
    const binding = accountVault(name);
    return (
      binding?.subject === subject &&
      binding.remoteName === remoteName &&
      (!binding.resourceId || binding.resourceId === resourceId)
    );
  });
  // A different account or an unlinked local vault can already use the remote name.
  const name =
    existing ?? (localNames.has(remoteName) ? vaultDatabaseName(resourceId) : remoteName);
  bindAccountVault(name, { subject, remoteName, resourceId });
  localNames.add(name);
  return name;
}

export function forgetAccountVault(databaseName: string) {
  if (typeof localStorage !== "undefined") localStorage.removeItem(prefix + databaseName);
}
