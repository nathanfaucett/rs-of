import { app } from "../app";
import {
  exportIdentityResumeKey,
  IdentityPasswordError,
  listUserIdentitySubjects,
  openUserIdentity,
  prepareIdentityPasswordChange,
  readUserIdentity,
  resumeUserIdentity,
  type UserIdentity,
} from "../user-identity";
import { type LockSettings, loadLockPolicy, saveLockPolicy } from "./lock";
import { masterPasswordIssue } from "./master-password";
import { accountVault, bindAccountVault } from "./storage/account-vaults";
import { importPassword, normalizeVaultName } from "./storage/crypto";
import { localVaultDatabaseNames } from "./storage/local-databases";
import { LOCAL_IDENTITY_SUBJECT, OTHER_ACCOUNT_VAULT } from "./storage/local-shared-vaults";
import { autofillVault, invalidateAutofill, refreshAutofill } from "./storage/mobile";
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
  hasMasterPassword: boolean;
  profileUnlocked: boolean;
  accountConflict?: boolean;
  vaults: VaultIdentity[];
  /** The unlocked vault identity, or null while the session holds no unlocked key. */
  unlocked: VaultIdentity | null;
  lockSettings: LockSettings | null;
}

export const ACCOUNT_PASSWORD_CONFLICT =
  "This account uses a different master password. Change this profile’s master password to match, or use a clean browser profile.";

export const ACCOUNT_VAULT_REQUIRED = "Open an account vault, then try again.";
const PROFILE_LOCKED = "Unlock Password Manager first.";

const profileLock = app.name("profile-identity");

export type AccountCredential = (password: CryptoKey, guard: () => void) => Promise<UserIdentity>;
export type AccountLink = (
  password: CryptoKey,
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
  } | null = null;
  private profile:
    | {
        identity: UserIdentity;
        password?: CryptoKey;
        resumeKey?: string;
        settings: LockSettings;
        identities: Map<string, UserIdentity>;
        conflictingAccounts: Set<string>;
      }
    | undefined;
  private accountScope?: string;
  private generation = crypto.randomUUID();
  private sessionListeners = new Set<
    (settings: LockSettings | null, profileUnlocked: boolean) => void
  >();
  private commitListeners = new Set<() => void>();
  private commitDatabases = new Map<string, Awaited<ReturnType<typeof openVaultDatabase>>>();
  private stopCommitListeners: Array<() => void> = [];
  private initialization: Promise<void> | undefined;

  private readonly checkDeadline?: () => void;
  private readonly extension: boolean;

  constructor(checkDeadline?: () => void, extension = false) {
    this.checkDeadline = checkDeadline;
    this.extension = extension;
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
    const request = this.generation;
    const hasMasterPassword =
      this.profile !== undefined ||
      (await readUserIdentity(LOCAL_IDENTITY_SUBJECT)) !== undefined ||
      (!this.extension && (await this.identitySubjects()).length > 0);
    const scope = this.accountScope;
    if (scope && this.profile && request === this.generation) {
      await this.inspectAccount(scope, request).catch(() => {});
    }
    const { profile, unlocked } = this;
    const accountConflict =
      profile && this.accountScope ? profile.conflictingAccounts.has(this.accountScope) : false;
    return {
      generation: this.generation,
      vaults,
      hasMasterPassword: hasMasterPassword || profile !== undefined,
      profileUnlocked: profile !== undefined,
      ...(accountConflict ? { accountConflict: true } : {}),
      unlocked: unlocked ? unlocked.identity : null,
      lockSettings: profile?.settings ?? null,
    };
  }

  /** Recheck persisted edits when an extension page asks for current state. */
  async checkForLocalCommits(): Promise<void> {
    const { unlocked } = this;
    if (unlocked === null) return;
    await this.commitDatabases.get(unlocked.identity.databaseName)?.checkForCommits();
  }

  /** The unlocked vault handle. It exists only inside this realm. */
  handle(): VaultHandle | null {
    return this.unlocked?.handle ?? null;
  }

  currentGeneration(): string {
    return this.generation;
  }

  subscribeToSessionChanges(
    listener: (settings: LockSettings | null, profileUnlocked: boolean) => void
  ): void {
    this.sessionListeners.add(listener);
  }

  /** Reads the vault list again, because another realm can add or restore a vault. */
  refreshVaults(): Promise<VaultIdentity[]> {
    return listVaults();
  }

  private async identitySubjects(): Promise<string[]> {
    if (!this.extension) return listUserIdentitySubjects();
    return (await readUserIdentity(LOCAL_IDENTITY_SUBJECT)) ? [LOCAL_IDENTITY_SUBJECT] : [];
  }

  async setAccountScope(scope?: string) {
    const previous = this.accountScope;
    if (previous === scope) return;
    this.accountScope = scope;
    // Restoring the same account at startup keeps the saved snapshot.
    const saved = autofillVault();
    const owner = saved === null ? undefined : (await accountVault(saved))?.subject;
    if (previous || (owner && owner !== scope)) await invalidateAutofill();
  }

  async setupMasterPassword(password: string, request: string = this.generation) {
    await requireStrongPassword(password);
    return navigator.locks.request(profileLock, async () => {
      this.requireGeneration(request);
      if (this.profile || (await this.identitySubjects()).length > 0) {
        throw new Error("A master password already exists. Unlock Password Manager.");
      }
      const material = await importPassword(password);
      const identity = await openUserIdentity(LOCAL_IDENTITY_SUBJECT, material, true, () =>
        this.requireGeneration(request)
      );
      return this.openProfile(identity, request, material);
    });
  }

  async unlockProfile(password: string, request: string = this.generation) {
    this.requireGeneration(request);
    if (!password) throw new Error("Master password is required.");
    if (this.profile) throw new Error("Password Manager is already unlocked.");
    return navigator.locks.request(profileLock, async () => {
      this.requireGeneration(request);
      const local = await readUserIdentity(LOCAL_IDENTITY_SUBJECT);
      const subjects = local ? [LOCAL_IDENTITY_SUBJECT] : await this.identitySubjects();
      const subject = subjects.includes(LOCAL_IDENTITY_SUBJECT)
        ? LOCAL_IDENTITY_SUBJECT
        : this.accountScope && subjects.includes(this.accountScope)
          ? this.accountScope
          : subjects[0];
      if (!subject) throw new Error("Create a master password first.");
      const material = await importPassword(password);
      const identity = await openUserIdentity(subject, material, false);
      return this.openProfile(identity, request, material);
    });
  }

  private async openProfile(
    identity: UserIdentity,
    request: string,
    password?: CryptoKey,
    resumeKey?: string
  ) {
    const settings = await loadLockPolicy(identity.record.subject);
    if (this.extension && password) {
      resumeKey = await exportIdentityResumeKey(identity.record, password);
    }
    this.requireGeneration(request);
    this.profile = {
      identity,
      password: this.extension ? undefined : password,
      resumeKey,
      settings,
      identities: new Map([[identity.record.subject, identity]]),
      conflictingAccounts: new Set(),
    };
    this.changeGeneration();
    return this.activationStatus();
  }

  exportExtensionProfileKey(): string {
    const key = this.requireProfile().resumeKey;
    if (!key) throw new Error("The extension session cannot resume.");
    return key;
  }

  async resumeExtensionProfile(key: string, active?: { identity: VaultIdentity; key: string }) {
    const request = this.generation;
    const identity = await resumeUserIdentity(LOCAL_IDENTITY_SUBJECT, key);
    const status = await this.openProfile(identity, request, undefined, key);
    if (!active) return status;
    if ((active.identity.subject ?? LOCAL_IDENTITY_SUBJECT) !== LOCAL_IDENTITY_SUBJECT) {
      throw new Error(OTHER_ACCOUNT_VAULT);
    }
    return this.open(resumeVault(active.identity, active.key, false), status.generation);
  }

  async createVault(name: string, request: string = this.generation) {
    const label = normalizeVaultName(name);
    const guard = () => this.requireGeneration(request);
    guard();
    const profile = this.requireProfile();
    let local = profile.identities.get(LOCAL_IDENTITY_SUBJECT);
    if (!local) {
      local = await navigator.locks.request(profileLock, async () => {
        const password = await this.verifiedPassword(guard);
        const existing = await readUserIdentity(LOCAL_IDENTITY_SUBJECT);
        if (!existing) await saveLockPolicy(LOCAL_IDENTITY_SUBJECT, profile.settings, guard);
        return openUserIdentity(LOCAL_IDENTITY_SUBJECT, password, true, guard);
      });
      guard();
      profile.identities.set(LOCAL_IDENTITY_SUBJECT, local);
    }
    return this.open(createVaultHandle(local, label, guard, false), request);
  }

  async selectVault(identity: VaultIdentity, request: string = this.generation) {
    this.requireGeneration(request);
    const subject = identity.subject ?? LOCAL_IDENTITY_SUBJECT;
    if (this.accountScope && subject !== this.accountScope && subject !== LOCAL_IDENTITY_SUBJECT) {
      throw new Error(OTHER_ACCOUNT_VAULT);
    }
    const owner = await this.identityFor(subject, request);
    this.requireGeneration(request);
    return this.open(unlockVault(owner, identity, false), request);
  }

  private async inspectAccount(scope: string, request: string) {
    const profile = this.requireProfile();
    if (profile.identities.has(scope) || profile.conflictingAccounts.has(scope)) return;
    if (!(await readUserIdentity(scope)) || request !== this.generation) return;
    try {
      await this.identityFor(scope, request);
    } catch (cause) {
      if (request === this.generation && !profile.conflictingAccounts.has(scope)) throw cause;
    }
  }

  private async identityFor(subject: string, request: string) {
    const profile = this.requireProfile();
    const identity = profile.identities.get(subject);
    if (identity) return identity;
    if (profile.conflictingAccounts.has(subject)) throw new Error(ACCOUNT_PASSWORD_CONFLICT);
    if (!profile.password) throw new Error(OTHER_ACCOUNT_VAULT);
    try {
      const opened = await openUserIdentity(subject, profile.password, false);
      this.requireGeneration(request);
      profile.identities.set(subject, opened);
      return opened;
    } catch (cause) {
      if (!(cause instanceof IdentityPasswordError) || subject === LOCAL_IDENTITY_SUBJECT)
        throw cause;
      this.requireGeneration(request);
      profile.conflictingAccounts.add(subject);
      throw new Error(ACCOUNT_PASSWORD_CONFLICT, { cause });
    }
  }

  private async verifiedPassword(guard: () => void) {
    guard();
    const { identity, password } = this.requireProfile();
    if (!password) throw new Error(PROFILE_LOCKED);
    const verified = await openUserIdentity(identity.record.subject, password, false);
    guard();
    if (verified.record.publicKey !== identity.record.publicKey) {
      throw new Error("Your master password data changed. Lock and unlock Password Manager.");
    }
    return password;
  }

  private async useAccount<T>(
    prepare: (password: CryptoKey, guard: () => void) => Promise<T>,
    identityOf: (result: T) => UserIdentity,
    guard: () => void
  ) {
    return navigator.locks.request(profileLock, async () => {
      const password = await this.verifiedPassword(guard);
      const profile = this.requireProfile();
      try {
        const result = await prepare(password, guard);
        guard();
        const account = identityOf(result);
        profile.identities.set(account.record.subject, account);
        return result;
      } catch (cause) {
        if (!(cause instanceof IdentityPasswordError)) throw cause;
        guard();
        if (this.accountScope) profile.conflictingAccounts.add(this.accountScope);
        throw new Error(ACCOUNT_PASSWORD_CONFLICT, { cause });
      }
    });
  }

  captureAccountIdentity(scope: string) {
    const generation = this.generation;
    const guard = () => this.requireGeneration(generation);
    guard();
    const account = this.requireProfile().identities.get(scope);
    if (!account || this.unlocked?.handle.subject !== scope) {
      throw new Error(ACCOUNT_VAULT_REQUIRED);
    }
    return {
      publicKey: account.record.publicKey,
      guard,
      openVaultId: async (ciphertext: string) => {
        guard();
        const wrapped = await openWrappedVaultKey(account.privateKey, ciphertext);
        wrapped?.vaultKey.fill(0);
        guard();
        return wrapped?.id;
      },
    };
  }

  async createAccountVault(name: string, credential: AccountCredential) {
    const label = normalizeVaultName(name);
    const request = this.generation;
    const guard = () => this.requireGeneration(request);
    const account = await this.useAccount(credential, (identity) => identity, guard);
    guard();
    return this.open(createVaultHandle(account, label, guard, false), request);
  }

  async linkLocalVault(prepare: AccountLink) {
    const current = this.unlocked;
    if (!current || current.handle.subject !== LOCAL_IDENTITY_SUBJECT) {
      throw new Error("Unlock a local vault before linking it.");
    }
    const request = this.generation;
    const { databaseName } = current.identity;
    return navigator.locks.request(`${app.name("link")}:${databaseName}`, async () => {
      this.requireGeneration(request);
      if (await accountVault(databaseName)) throw new Error("This vault is already linked.");
      const guard = () => this.requireGeneration(request);
      const { account, remoteName, resourceId } = await this.useAccount(
        (password, check) => prepare(password, check, current.identity),
        (prepared) => prepared.account,
        guard
      );
      const subject = account.record.subject;
      guard();
      await current.handle.protectForAccount(account.record.publicKey, guard);
      guard();
      return this.open(unlockVault(account, { ...current.identity, subject }, false), request, () =>
        bindAccountVault(databaseName, { subject, remoteName, resourceId })
      );
    });
  }

  private requireProfile() {
    this.checkDeadline?.();
    if (!this.profile) throw new Error(PROFILE_LOCKED);
    return this.profile;
  }

  private async opensConflictingAccount(password: string) {
    for (const subject of this.requireProfile().conflictingAccounts) {
      try {
        await openUserIdentity(subject, password, false);
        return true;
      } catch (cause) {
        if (!(cause instanceof IdentityPasswordError)) throw cause;
      }
    }
    return false;
  }

  async changeMasterPassword(current: string, next: string) {
    const request = this.generation;
    const guard = () => this.requireGeneration(request);
    const profile = this.requireProfile();
    // The repair of a conflict must use the password that the account already has.
    if (!(await this.opensConflictingAccount(next))) await requireStrongPassword(next);
    return navigator.locks.request(profileLock, async () => {
      guard();
      const anchor = profile.identity.record.subject;
      const oldPassword = await importPassword(current);
      const newPassword = await importPassword(next);
      const primary = await prepareIdentityPasswordChange(anchor, oldPassword, newPassword);
      const subjects = (await this.identitySubjects()).filter((subject) => subject !== anchor);
      const changes = await Promise.all(
        subjects.map(async (subject) => {
          try {
            return await prepareIdentityPasswordChange(subject, oldPassword, newPassword, true);
          } catch (cause) {
            if (!(cause instanceof IdentityPasswordError)) throw cause;
            throw new Error(ACCOUNT_PASSWORD_CONFLICT, { cause });
          }
        })
      );
      guard();
      await invalidateAutofill();
      guard();
      // Commit the profile anchor last so a retry can finish with the same two passwords.
      try {
        for (const change of changes) await change?.(guard);
        await primary?.(guard);
      } catch (cause) {
        throw new Error("Password change was interrupted. Retry with the same two passwords.", {
          cause,
        });
      }
      guard();
      profile.identity = await openUserIdentity(anchor, newPassword, false);
      guard();
      if (this.extension) {
        profile.resumeKey = await exportIdentityResumeKey(profile.identity.record, newPassword);
        guard();
      } else {
        profile.password = newPassword;
        if (this.unlocked) void refreshAutofill(this.unlocked.handle, newPassword).catch(() => {});
      }
      profile.conflictingAccounts.clear();
      return this.activationStatus();
    });
  }

  private async open(
    opening: Promise<VaultHandle>,
    request: string,
    beforeActivate?: () => Promise<void>
  ): Promise<VaultSessionStatus> {
    const handle = await opening;
    let activated = false;
    try {
      this.requireGeneration(request);
      await this.openCommitDatabases();
      this.requireGeneration(request);
      this.requireProfile();
      if (beforeActivate) {
        await beforeActivate();
        this.requireGeneration(request);
      }
      this.activate(handle);
      activated = true;
    } finally {
      if (!activated) await handle.close();
    }
    // Autofill is optional. A failed snapshot must not keep the User out of the vault.
    void refreshAutofill(handle, this.profile?.password).catch(() => {});
    return this.activationStatus();
  }

  /** Retires the unlocked vault and reads the vault list again. */
  async lockVault(): Promise<VaultSessionStatus> {
    this.profile = undefined;
    this.retire();
    this.changeGeneration();
    return this.status();
  }

  /** Confirms and saves new lock settings. A superseded save returns null. */
  async saveLockSettings(settings: LockSettings): Promise<LockSettings | null> {
    const profile = this.profile;
    if (!profile) return null;
    const request = this.generation;
    const subject = profile.identity.record.subject;
    const handle = this.unlocked?.handle;
    const confirmed =
      handle?.subject === subject
        ? await handle.saveLockSettings(settings)
        : await saveLockPolicy(subject, settings, () => this.requireGeneration(request)).then(
            () => settings
          );
    if (request !== this.generation || this.profile !== profile) return null;
    profile.settings = confirmed;
    return confirmed;
  }

  subscribeToCommits(listener: () => void): () => void {
    this.commitListeners.add(listener);
    return () => this.commitListeners.delete(listener);
  }

  dispose(): void {
    this.generation = crypto.randomUUID();
    this.profile = undefined;
    this.retire();
    for (const stop of this.stopCommitListeners) stop();
    this.stopCommitListeners = [];
    for (const database of this.commitDatabases.values()) database.close();
    this.commitDatabases.clear();
    this.initialization = undefined;
    this.commitListeners.clear();
  }

  private activate(handle: VaultHandle) {
    this.retire();
    const identity = vaultIdentityOf(handle);
    if (this.checkDeadline) handle.setDeadlineCheck(this.checkDeadline);
    this.unlocked = { identity, handle };
    this.changeGeneration();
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

  private changeGeneration() {
    this.generation = crypto.randomUUID();
    for (const listener of this.sessionListeners)
      listener(this.profile?.settings ?? null, this.profile !== undefined);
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
      this.stopCommitListeners.push(database.onCommit(() => this.afterCommit(databaseName)));
    }
  }

  /** Refreshes the selector and the unlocked snapshot after a commit to a local database. */
  private afterCommit(databaseName: string) {
    const { unlocked } = this;
    if (unlocked !== null && unlocked.identity.databaseName === databaseName) {
      unlocked.handle.invalidateItemsCache();
      void invalidateAutofill()
        .then(() => refreshAutofill(unlocked.handle, this.profile?.password))
        .catch(() => {});
    }
    for (const listener of this.commitListeners) listener();
  }
}

async function requireStrongPassword(password: string) {
  const issue = await masterPasswordIssue(password);
  if (issue) throw new Error(issue);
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
