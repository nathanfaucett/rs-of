import { withProfileStore } from "$lib/vault/storage/profile-store";

export type SavedSyncSession = { node: string; entries: Record<string, string> };

const storeName = "password-manager-sync-session";

export function readSyncSession(): Promise<SavedSyncSession | undefined> {
  return withProfileStore(storeName, "readonly", (store) => store.get("current"));
}

export async function saveSyncSession(session: SavedSyncSession | undefined): Promise<void> {
  if (session)
    await withProfileStore(storeName, "readwrite", (store) => store.put(session, "current"));
  else await withProfileStore(storeName, "readwrite", (store) => store.delete("current"));
}

/** The extension shares one local identity across its vaults, so only one account can sync it. */
export async function claimSyncOwner(scope: string): Promise<boolean> {
  return navigator.locks.request(storeName, async () => {
    const owner = await withProfileStore(storeName, "readonly", (store) => store.get("owner"));
    if (owner !== undefined) return owner === scope;
    await withProfileStore(storeName, "readwrite", (store) => store.put(scope, "owner"));
    return true;
  });
}
