import { Database } from "@ofsdk/sql";
import { app } from "$lib/app";
import { isVaultDatabaseName } from "./vault-format";

const IDENTITY_PREFIX = `${app.name("identity")}.`;

export function isIdentityDatabaseName(name: string): boolean {
  return name.startsWith(IDENTITY_PREFIX);
}

/** Every local User identity database, without opening it. */
export async function localIdentityDatabaseNames(): Promise<string[]> {
  return (await Database.list()).filter(isIdentityDatabaseName);
}

/** Every local vault database, including the primary one. Local names are a local choice. */
export async function localVaultDatabaseNames(): Promise<string[]> {
  return (await Database.list()).filter(isVaultDatabaseName);
}
