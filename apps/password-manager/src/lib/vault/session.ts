import { type BackupRestore, prepareBackupRestore } from "./backup";
import type { LockSettings } from "./lock";
import { localVaultDatabaseNames } from "./storage/local-databases";
import { openVaultDatabase } from "./storage/shared-database";
import type { VaultIdentity } from "./storage/VaultRegistry";
import { PRIMARY_VAULT_DATABASE_NAME } from "./storage/vault-format";
import {
  createVault as createVaultHandle,
  listVaults,
  unlockVault,
  type VaultHandle,
} from "./vault";

/**
 * The vault session owns every local vault database of one realm: the vault list,
 * the unlocked vault handle and its key, and the decrypted item snapshot.
 *
 * The extension background service worker keeps one session. A browser page keeps
 * its own. The session never navigates and never reads page state, so both realms
 * share this module unchanged.
 */
export interface VaultSessionStatus {
  generation: string;
  vaults: VaultIdentity[];
  /** The unlocked vault identity, or null while the session holds no unlocked key. */
  unlocked: VaultIdentity | null;
  lockSettings: LockSettings | null;
}

export class VaultSession {
  private unlocked: {
    identity: VaultIdentity;
    handle: VaultHandle;
    settings: LockSettings;
  } | null = null;
  private generation = crypto.randomUUID();
  private sessionListeners = new Set<(settings: LockSettings | null) => void>();
  private commitListeners = new Set<() => void>();
  private commitDatabases = new Map<string, Awaited<ReturnType<typeof openVaultDatabase>>>();
  private stopCommitListeners: Array<() => void> = [];
  private initialization: Promise<void> | undefined;
  /** The validated backup that one confirm can still apply. */
  private pendingRestore: BackupRestore | null = null;

  /** Opens the commit watchers and reads the vault list. Repeated calls share one start. */
  start(): Promise<void> {
    if (!this.initialization) {
      this.initialization = (async () => {
        await this.openCommitDatabases();
        await this.refreshVaults();
      })().catch((cause: unknown) => {
        this.initialization = undefined;
        throw cause;
      });
    }
    return this.initialization;
  }

  /**
   * The current session state. The list is read again, because another realm
   * can create or restore a vault while this one answers a request.
   */
  async status(): Promise<VaultSessionStatus> {
    const vaults = await this.refreshVaults();
    const unlocked = this.unlocked;
    return {
      generation: this.generation,
      vaults,
      unlocked: unlocked ? unlocked.identity : null,
      lockSettings: unlocked ? unlocked.settings : null,
    };
  }

  /** The unlocked vault handle. It exists only inside this realm. */
  handle(): VaultHandle | null {
    return this.unlocked?.handle ?? null;
  }

  currentGeneration(): string {
    return this.generation;
  }

  subscribeToSessionChanges(listener: (settings: LockSettings | null) => void): void {
    this.sessionListeners.add(listener);
  }

  /** Reads the vault list again, because another realm can add or restore a vault. */
  refreshVaults(): Promise<VaultIdentity[]> {
    return listVaults();
  }

  async createVault(
    password: string,
    name: string,
    request: string = this.generation
  ): Promise<VaultSessionStatus> {
    this.requireGeneration(request);
    const handle = await createVaultHandle(password, name.trim());
    let activated = false;
    try {
      await this.openCommitDatabases();
      this.requireGeneration(request);
      const settings = await handle.loadLockSettings();
      this.requireGeneration(request);
      this.activate(handle, settings);
      activated = true;
    } finally {
      if (!activated) await handle.close();
    }
    return this.activationStatus();
  }

  async unlockVault(
    password: string,
    identity: VaultIdentity,
    request: string = this.generation
  ): Promise<VaultSessionStatus> {
    this.requireGeneration(request);
    const handle = await unlockVault(password, identity);
    let activated = false;
    try {
      await this.openCommitDatabases();
      this.requireGeneration(request);
      const settings = await handle.loadLockSettings();
      this.requireGeneration(request);
      this.activate(handle, settings);
      activated = true;
    } finally {
      if (!activated) await handle.close();
    }
    return this.activationStatus();
  }

  /** Retires the unlocked vault and reads the vault list again. */
  async lockVault(): Promise<VaultSessionStatus> {
    this.retire();
    this.changeGeneration(null);
    return this.status();
  }

  /**
   * Validates an encrypted backup and its password without writing anything, and
   * keeps the prepared restore until the client confirms it.
   */
  async prepareRestore(password: string, backup: string): Promise<BackupRestore> {
    const prepared = await prepareBackupRestore(password, backup);
    this.pendingRestore = prepared;
    return prepared;
  }

  /** Applies the prepared restore and returns the restored vault identity. */
  async confirmRestore(): Promise<VaultIdentity> {
    const prepared = this.pendingRestore;
    if (!prepared) throw new Error("No validated backup is waiting for a restore.");
    this.pendingRestore = null;
    try {
      return await prepared.restore();
    } catch (error) {
      this.pendingRestore = prepared;
      throw error;
    }
  }

  /** Confirms and saves new lock settings. A superseded save returns null. */
  async saveLockSettings(settings: LockSettings): Promise<LockSettings | null> {
    const current = this.unlocked;
    if (!current) return null;
    const request = this.generation;
    const confirmed = await current.handle.saveLockSettings(settings);
    if (request !== this.generation || this.unlocked !== current) return null;
    current.settings = confirmed;
    return confirmed;
  }

  subscribeToCommits(listener: () => void): () => void {
    this.commitListeners.add(listener);
    return () => this.commitListeners.delete(listener);
  }

  dispose(): void {
    this.generation = crypto.randomUUID();
    this.pendingRestore = null;
    this.retire();
    for (const stop of this.stopCommitListeners) stop();
    this.stopCommitListeners = [];
    for (const database of this.commitDatabases.values()) database.close();
    this.commitDatabases.clear();
    this.initialization = undefined;
    this.commitListeners.clear();
  }

  private activate(handle: VaultHandle, settings: LockSettings) {
    this.retire();
    const identity = vaultIdentityOf(handle);
    this.unlocked = { identity, handle, settings };
    this.changeGeneration(settings);
  }

  private async activationStatus() {
    const generation = this.generation;
    const status = await this.status();
    this.requireGeneration(generation);
    return status;
  }

  private requireGeneration(request: string) {
    if (request !== this.generation) throw new Error("Vault session changed.");
  }

  private changeGeneration(settings: LockSettings | null) {
    this.generation = crypto.randomUUID();
    for (const listener of this.sessionListeners) listener(settings);
  }

  private retire() {
    const previous = this.unlocked;
    this.unlocked = null;
    if (previous) void previous.handle.close();
  }

  /** Every local vault database reports its own commits; no database spans two vaults. */
  private async openCommitDatabases() {
    const names = new Set([PRIMARY_VAULT_DATABASE_NAME, ...(await localVaultDatabaseNames())]);
    for (const databaseName of names) {
      if (this.commitDatabases.has(databaseName)) continue;
      const database = await openVaultDatabase(databaseName);
      // A pristine database must report the first remote restore too.
      this.commitDatabases.set(databaseName, database);
      this.stopCommitListeners.push(database.onCommit(() => this.afterCommit()));
    }
  }

  /** Refreshes the selector and the unlocked snapshot after a commit to a local database. */
  private afterCommit() {
    this.unlocked?.handle.invalidateItemsCache();
    for (const listener of this.commitListeners) listener();
  }
}

function vaultIdentityOf(handle: VaultHandle): VaultIdentity {
  return {
    id: handle.id,
    label: handle.name,
    status: "ready",
    databaseName: handle.databaseName,
    subject: handle.subject,
  };
}

export type { VaultHandle, VaultIdentity };
