import { openUserIdentity, type UserIdentity } from "../user-identity";
import type { LockSettings } from "./lock";
import { accountVault, bindAccountVault } from "./storage/account-vaults";
import { localVaultDatabaseNames } from "./storage/local-databases";
import { LOCAL_IDENTITY_SUBJECT } from "./storage/local-shared-vaults";
import { openWrappedVaultKey } from "./storage/protected-vault-key";
import { openVaultDatabase } from "./storage/shared-database";
import type { VaultIdentity } from "./storage/VaultRegistry";
import { PRIMARY_VAULT_DATABASE_NAME } from "./storage/vault-format";
import {
  createVault as createVaultHandle,
  listVaults,
  resumeVault,
  unlockVault,
  type VaultHandle,
} from "./vault";

/**
 * The vault session owns every local vault database of one realm: the vault list,
 * the unlocked identity, the active vault handle, and its decrypted item snapshot.
 *
 * The extension background service worker keeps one session. A browser page keeps
 * its own. The session never navigates and never reads page state, so both realms
 * share this module unchanged.
 */
export interface VaultSessionStatus {
  generation: string;
  unlockId?: string;
  vaults: VaultIdentity[];
  /** The unlocked vault identity, or null while the session holds no unlocked key. */
  unlocked: VaultIdentity | null;
  lockSettings: LockSettings | null;
}

export type AccountCredential = (guard: () => void) => Promise<UserIdentity>;
export type AccountLink = (
  guard: () => void,
  vault: VaultIdentity
) => Promise<{
  account: UserIdentity;
  remoteName: string;
  resourceId?: string;
}>;

export class VaultSession {
  private unlocked: {
    identity: VaultIdentity;
    handle: VaultHandle;
    settings: LockSettings;
  } | null = null;
  private localIdentity: UserIdentity | undefined;
  private generation = crypto.randomUUID();
  private sessionListeners = new Set<(settings: LockSettings | null) => void>();
  private commitListeners = new Set<() => void>();
  private commitDatabases = new Map<string, Awaited<ReturnType<typeof openVaultDatabase>>>();
  private stopCommitListeners: Array<() => void> = [];
  private initialization: Promise<void> | undefined;

  private readonly checkDeadline: (() => void) | undefined;

  constructor(checkDeadline?: () => void) {
    this.checkDeadline = checkDeadline;
  }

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

  async createVault(password: string, name: string, request: string = this.generation) {
    this.requireGeneration(request);
    const local = this.checkDeadline
      ? await openUserIdentity(LOCAL_IDENTITY_SUBJECT, password)
      : undefined;
    this.requireGeneration(request);
    return this.open(
      createVaultHandle(
        local ?? password,
        name.trim(),
        () => this.requireGeneration(request),
        false
      ),
      request,
      local
    );
  }

  captureAccountIdentity(scope: string) {
    const generation = this.generation;
    const guard = () => this.requireGeneration(generation);
    guard();
    const { record } = this.requireLocalIdentity();
    if (record.subject !== scope) throw new Error("Unlock an account vault first.");
    return {
      publicKey: record.publicKey,
      guard,
      openVaultId: async (ciphertext: string) => {
        guard();
        const wrapped = await openWrappedVaultKey(
          this.requireLocalIdentity().privateKey,
          ciphertext
        );
        wrapped?.vaultKey.fill(0);
        guard();
        return wrapped?.id;
      },
    };
  }

  async unlockVault(password: string, identity: VaultIdentity, request: string = this.generation) {
    this.requireGeneration(request);
    const local = this.checkDeadline
      ? await openUserIdentity(identity.subject ?? LOCAL_IDENTITY_SUBJECT, password, false)
      : undefined;
    this.requireGeneration(request);
    return this.open(unlockVault(local ?? password, identity, false), request, local);
  }

  resumeExtensionVault(identity: VaultIdentity, key: string) {
    return this.open(resumeVault(identity, key, false), this.generation);
  }

  async createAccountVault(name: string, credential: AccountCredential) {
    const request = this.generation;
    const guard = () => this.requireGeneration(request);
    const account = await credential(guard);
    guard();
    return this.open(createVaultHandle(account, name.trim(), guard, false), request, account);
  }

  async linkLocalVault(prepare: AccountLink) {
    const current = this.unlocked;
    if (!current || current.handle.subject !== LOCAL_IDENTITY_SUBJECT) {
      throw new Error("Unlock a local vault before linking it.");
    }
    const request = this.generation;
    const { databaseName } = current.identity;
    return navigator.locks.request(`password-manager:link:${databaseName}`, async () => {
      this.requireGeneration(request);
      if (accountVault(databaseName)) throw new Error("This vault is already linked.");
      const guard = () => this.requireGeneration(request);
      const { account, remoteName, resourceId } = await prepare(guard, current.identity);
      const subject = account.record.subject;
      guard();
      await current.handle.protectForAccount(account.record.publicKey, guard);
      guard();
      return this.open(
        unlockVault(account, { ...current.identity, subject }, false),
        request,
        account,
        undefined,
        () => bindAccountVault(databaseName, { subject, remoteName, resourceId })
      );
    });
  }

  async createLocalVault(name: string) {
    const request = this.generation;
    const local = this.requireLocalIdentity();
    return this.open(
      createVaultHandle(local, name.trim(), () => this.requireGeneration(request), false),
      request,
      local,
      this.unlocked?.settings
    );
  }

  async selectLocalVault(identity: VaultIdentity) {
    const request = this.generation;
    const local = this.requireLocalIdentity();
    return this.open(unlockVault(local, identity, false), request, local, this.unlocked?.settings);
  }

  private requireLocalIdentity(): UserIdentity {
    this.checkDeadline?.();
    if (!this.localIdentity) throw new Error("Unlock Password Manager first.");
    return this.localIdentity;
  }

  private async open(
    opening: Promise<VaultHandle>,
    request: string,
    local?: UserIdentity,
    currentSettings?: LockSettings,
    beforeActivate?: () => void
  ): Promise<VaultSessionStatus> {
    const handle = await opening;
    let activated = false;
    try {
      this.requireGeneration(request);
      await this.openCommitDatabases();
      const settings = currentSettings ?? (await handle.loadLockSettings());
      this.requireGeneration(request);
      beforeActivate?.();
      this.localIdentity = local;
      this.activate(handle, settings);
      activated = true;
    } finally {
      if (!activated) await handle.close();
    }
    return this.activationStatus();
  }

  /** Retires the unlocked vault and reads the vault list again. */
  async lockVault(): Promise<VaultSessionStatus> {
    this.localIdentity = undefined;
    this.retire();
    this.changeGeneration(null);
    return this.status();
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
    this.localIdentity = undefined;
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
    if (this.checkDeadline) handle.setDeadlineCheck(this.checkDeadline);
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
    this.checkDeadline?.();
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
