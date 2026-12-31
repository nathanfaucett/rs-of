import type { Client, Row } from "@ofsdk/sql";

import { accountVault } from "./account-vaults";
import { readSharedVaultBinding } from "./local-shared-vaults";
import { dbParam, parseVaultRow, type VaultRow } from "./vault-format";

export interface VaultIdentity {
  id: string;
  label: string;
  status: "ready";
  /** The local database that holds this vault. A local choice, not part of the synced identity. */
  databaseName: string;
  /**
   * The User identity that opens this vault with a password. A local choice, never synced.
   * Unlinked vaults use the local identity.
   */
  subject?: string;
}

/**
 * VaultRegistry reads the vaults table of one local database.
 * Each vault lives in its own database, so identity always carries its database name.
 */
export class VaultRegistry {
  private client: Client;

  constructor(client: Client) {
    this.client = client;
  }

  /**
   * List all vault identities from the vaults table.
   * Used by the vault selector UI.
   */
  async listVaultIdentities(databaseName: string): Promise<VaultIdentity[]> {
    const results = await this.client.execute(
      `SELECT id, name, created_at, status FROM vaults`,
      (row: Row) => {
        const vault = parseVaultRow(row);
        return {
          id: vault.id,
          label: vault.name,
          status: "ready" as const,
          databaseName,
        };
      }
    );
    if (results.length === 0) return results;
    const owned = await accountVault(databaseName);
    const subject = owned ? owned.subject : (await readSharedVaultBinding(databaseName))?.subject;
    return results.map((vault) => ({ ...vault, subject }));
  }

  /**
   * Find a specific vault by ID.
   * Throws if not found.
   */
  async findVault(id: string): Promise<Omit<VaultIdentity, "databaseName" | "subject">> {
    const results = await this.client.execute(
      `SELECT id, name, created_at, status FROM vaults WHERE id = ?`,
      (row: Row) => {
        const vault = parseVaultRow(row);
        return {
          id: vault.id,
          label: vault.name,
          status: "ready" as const,
        };
      },
      [dbParam(id)]
    );
    if (!results[0]) throw new Error(`Vault ${id} not found`);
    return results[0];
  }

  /**
   * Get vault metadata for unlock.
   * Returns the full vault row.
   */
  async getVaultMeta(id: string): Promise<VaultRow | null> {
    const results = await this.client.execute(
      `SELECT id, name, created_at, status FROM vaults WHERE id = ?`,
      (row: Row) => parseVaultRow(row),
      [dbParam(id)]
    );
    return results[0] ?? null;
  }
}

/**
 * Factory function to create a VaultRegistry for one local vault database.
 */
export function createVaultRegistry(client: Client): VaultRegistry {
  return new VaultRegistry(client);
}
