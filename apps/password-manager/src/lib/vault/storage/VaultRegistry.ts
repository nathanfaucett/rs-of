import type { Client, Row } from "@ofsdk/sql";

import { dbParam, parseVaultRow, type VaultRow } from "./vault-format";

export interface VaultIdentity {
  id: string;
  label: string;
  status: "ready";
}

/**
 * VaultRegistry replaces the IndexedDB registry (registry.ts).
 * All operations use the shared SQLite DB via typed execute().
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
  async listVaultIdentities(): Promise<VaultIdentity[]> {
    const results = await this.client.execute(
      `SELECT id, name, salt, iv, created_at, authentication, status FROM vaults`,
      (row: Row) => {
        const vault = parseVaultRow(row);
        return {
          id: vault.id,
          label: vault.name,
          status: "ready" as const,
        };
      }
    );
    return results;
  }

  /**
   * Find a specific vault by ID.
   * Throws if not found.
   */
  async findVault(id: string): Promise<VaultIdentity> {
    const results = await this.client.execute(
      `SELECT id, name, salt, iv, created_at, authentication, status FROM vaults WHERE id = ?`,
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
   * Delete a vault and all its data.
   * Manually deletes from all related tables since FK CASCADE is not used.
   */
  async deleteVault(id: string): Promise<void> {
    const tx = await this.client.transaction();
    try {
      await tx.executeRaw(`DELETE FROM secrets WHERE vault_id = ?`, [dbParam(id)]);
      await tx.executeRaw(`DELETE FROM folders WHERE vault_id = ?`, [dbParam(id)]);
      await tx.executeRaw(`DELETE FROM lock_settings WHERE vault_id = ?`, [dbParam(id)]);
      await tx.executeRaw(`DELETE FROM vaults WHERE id = ?`, [dbParam(id)]);
      await tx.commit();
    } catch (e) {
      await tx.rollback();
      throw e;
    }
  }

  /**
   * Get vault metadata for unlock (salt, iv, authentication).
   * Returns the full vault row for key derivation and verification.
   */
  async getVaultMeta(id: string): Promise<VaultRow | null> {
    const results = await this.client.execute(
      `SELECT id, name, salt, iv, created_at, authentication, status FROM vaults WHERE id = ?`,
      (row: Row) => parseVaultRow(row),
      [dbParam(id)]
    );
    return results[0] ?? null;
  }
}

/**
 * Factory function to create VaultRegistry from SharedDb client.
 */
export function createVaultRegistry(client: Client): VaultRegistry {
  return new VaultRegistry(client);
}
