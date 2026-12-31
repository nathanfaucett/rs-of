import type { PeerRoom } from "@ofsdk/sdk";
import * as v from "valibot";
import { app } from "$lib/app";
import { isVaultDatabaseName, PRIMARY_VAULT_DATABASE_NAME } from "$lib/vault/storage/vault-format";

export function roomDatabase(
  bound: string | undefined,
  open: string | undefined,
  available: readonly { databaseName: string }[],
  extension: boolean
): string | undefined {
  if (bound || open) return bound ?? open;
  if (extension || !available.length) return PRIMARY_VAULT_DATABASE_NAME;
  return available.length === 1 ? available[0]?.databaseName : undefined;
}

const RoomVaultSchema = v.strictObject({
  databaseName: v.pipe(v.string(), v.check(isVaultDatabaseName)),
  /** This device created the Room, so it sends its encrypted local identity to new devices. */
  offerLocalIdentity: v.optional(v.literal(true)),
});

/** The one local vault that a Room syncs. Other vaults can still use Storage. */
export function roomVault(room: PeerRoom | undefined) {
  return room && v.parse(RoomVaultSchema, room.details);
}

const pristineKey = (databaseName: string) => `pristine-vault:${databaseName}`;

/** Records that this device saw a vault database before it had any history. */
export function recordPristineVault(databaseName: string): Promise<void> {
  return app.local.update(async (settings) => {
    if (!(await settings.get(pristineKey(databaseName))))
      await settings.set(pristineKey(databaseName), true);
  });
}

/** Direct sync needs a known history, because it can merge into a vault only from its start. */
export async function requirePristineVault(databaseName: string): Promise<void> {
  if ((await app.local.get(pristineKey(databaseName))) === true) return;
  throw new Error(
    "This vault has unknown sync history. Back it up and import it in a new browser profile to use direct sync."
  );
}
