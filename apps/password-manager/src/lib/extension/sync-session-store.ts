import { app } from "$lib/app";

export type SavedSyncSession = { node: string; entries: Record<string, string> };

const sessionKey = "extension:sync-session";
const ownerKey = "extension:sync-owner";

export function readSyncSession(): Promise<SavedSyncSession | undefined> {
  return app.local.get<SavedSyncSession>(sessionKey);
}

export function saveSyncSession(session: SavedSyncSession | undefined): Promise<void> {
  return app.local.update(async (settings) => {
    if (session) await settings.set(sessionKey, session);
    else await settings.delete(sessionKey);
  });
}

/** The extension shares one local identity across its vaults, so only one account can sync it. */
export function claimSyncOwner(scope: string): Promise<boolean> {
  return app.local.update(async (settings) => {
    const owner = await settings.get<string>(ownerKey);
    if (owner === undefined) await settings.set(ownerKey, scope);
    return owner === undefined || owner === scope;
  });
}
