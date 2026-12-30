import { isExtension } from "$lib/shared/runtime";
import type { LockSettings } from "$lib/vault/lock";
import {
  type AccountCredential,
  type AccountLink,
  VaultSession,
  type VaultSessionStatus,
} from "$lib/vault/session";
import type { VaultHandleLike } from "$lib/vault/types";
import type { VaultIdentity } from "$lib/vault/vault";
import { listenToWorker, sendRequest, workerVaultHandle } from "./client";
import { type SessionBinding, StaleSessionError } from "./protocol";

/**
 * The page side of the vault session. A browser page owns its session in the
 * page. The extension popup talks to the background service worker, which owns
 * the session, so the page opens no vault database at all.
 */
export interface VaultTransport {
  start(): Promise<void>;
  checkSession?(activity?: boolean): Promise<void>;
  /** The last status the session reported. The web session keeps its own; the worker answers. */
  status(): VaultSessionStatus;
  refreshVaults(): Promise<VaultIdentity[]>;
  refreshStatus(): Promise<VaultSessionStatus>;
  setAccountScope?(scope?: string): Promise<void>;
  setupMasterPassword(password: string): Promise<VaultSessionStatus>;
  unlockProfile(password: string): Promise<VaultSessionStatus>;
  createVault(name: string): Promise<VaultSessionStatus>;
  selectVault(identity: VaultIdentity): Promise<VaultSessionStatus>;
  captureAccountIdentity?(scope: string): ReturnType<VaultSession["captureAccountIdentity"]>;
  createAccountVault?(name: string, credential: AccountCredential): Promise<VaultSessionStatus>;
  linkLocalVault?(prepare: AccountLink): Promise<VaultSessionStatus>;
  changeMasterPassword?(current: string, next: string): Promise<VaultSessionStatus>;
  lockVault(): Promise<VaultSessionStatus>;
  /** Confirmed lock settings, or null when this page no longer owns the session. */
  saveLockSettings(settings: LockSettings): Promise<LockSettings | null>;
  /** The handle of the unlocked vault, or null while the vault is locked. */
  handle(): VaultHandleLike | null;
  /** Reports a commit, a state change, or a worker notice. */
  onCommit(listener: () => void): () => void;
  /** Releases the session, for a page that closes. */
  dispose(): void;
}

export type { VaultSessionStatus };

function emptyStatus(): VaultSessionStatus {
  return {
    generation: "",
    hasMasterPassword: false,
    profileUnlocked: false,
    vaults: [],
    unlocked: null,
    lockSettings: null,
  };
}

/** The session of this page, for the web application, which has no worker. */
export function localVaultTransport(checkDeadline: () => void): VaultTransport {
  const session = new VaultSession(checkDeadline);
  let status: VaultSessionStatus = emptyStatus();
  return {
    async start() {
      await session.start();
      status = await session.status();
    },
    status: () => status,
    refreshVaults: () => session.refreshVaults(),
    refreshStatus: async () => {
      status = await session.status();
      return status;
    },
    setAccountScope: (scope) => session.setAccountScope(scope),
    async setupMasterPassword(password) {
      status = await session.setupMasterPassword(password);
      return status;
    },
    async createVault(name) {
      status = await session.createVault(name);
      return status;
    },
    async unlockProfile(password) {
      status = await session.unlockProfile(password);
      return status;
    },
    async selectVault(identity) {
      status = await session.selectVault(identity);
      return status;
    },
    captureAccountIdentity: (scope) => session.captureAccountIdentity(scope),
    async createAccountVault(name, credential) {
      status = await session.createAccountVault(name, credential);
      return status;
    },
    async linkLocalVault(credential) {
      status = await session.linkLocalVault(credential);
      return status;
    },
    async changeMasterPassword(current, next) {
      status = await session.changeMasterPassword(current, next);
      return status;
    },
    async lockVault() {
      status = await session.lockVault();
      return status;
    },
    saveLockSettings: (settings) => session.saveLockSettings(settings),
    handle: () => session.handle(),
    onCommit: (listener) => session.subscribeToCommits(listener),
    dispose: () => session.dispose(),
  };
}

/** The session of the background service worker, for every extension page. */
export function workerVaultTransport(): VaultTransport {
  let status: VaultSessionStatus = emptyStatus();
  let handle: VaultHandleLike | null = null;
  const listeners = new Set<() => void>();
  let latest: Promise<VaultSessionStatus> | undefined;
  let stopWorkerNotices: (() => void) | undefined;

  function binding(): SessionBinding | null {
    return status.unlocked && { vaultId: status.unlocked.id, generation: status.generation };
  }

  function adopt(next: VaultSessionStatus) {
    const previous = status;
    status = next;
    if (next.generation !== previous.generation || next.unlocked?.id !== previous.unlocked?.id) {
      void handle?.close();
      const owner = binding();
      handle =
        next.unlocked && owner ? workerVaultHandle(next.unlocked, owner, () => stale(owner)) : null;
    }
    for (const listener of listeners) listener();
    return status;
  }

  function stale(owner: SessionBinding) {
    if (owner.generation !== status.generation || owner.vaultId !== status.unlocked?.id) return;
    void handle?.close();
    void resync().catch(() => {});
  }

  function resync(): Promise<VaultSessionStatus> {
    const request = sendRequest({ type: "session:status" }).then(
      (next): VaultSessionStatus | Promise<VaultSessionStatus> =>
        latest === request ? adopt(next) : (latest ?? status),
      (error: unknown): VaultSessionStatus | Promise<VaultSessionStatus> => {
        if (latest !== request) return latest ?? status;
        if (status.profileUnlocked) {
          adopt({
            ...status,
            profileUnlocked: false,
            unlocked: null,
            lockSettings: null,
            unlockId: undefined,
          });
        }
        throw error;
      }
    );
    latest = request;
    return request;
  }

  async function confirmActivation(result: VaultSessionStatus) {
    const current = await resync();
    if (current.generation !== result.generation || !current.profileUnlocked) {
      throw new Error(StaleSessionError);
    }
    return current;
  }

  return {
    async start() {
      await resync();
    },
    async checkSession(activity) {
      if (!status.profileUnlocked) return;
      const owner = binding() ?? { generation: status.generation };
      if (activity) {
        try {
          await sendRequest({ type: "session:activity", binding: owner });
          return;
        } catch (error) {
          if ("vaultId" in owner && error instanceof Error && error.message === StaleSessionError) {
            stale(owner);
          }
        }
      }
      await resync();
    },
    status: () => status,
    refreshVaults: async () => (await sendRequest({ type: "session:status" })).vaults,
    refreshStatus: resync,
    setupMasterPassword: async (password) =>
      confirmActivation(await sendRequest({ type: "vault:setup", password })),
    unlockProfile: async (password) =>
      confirmActivation(await sendRequest({ type: "vault:unlock", password })),
    createVault: async (name) =>
      confirmActivation(await sendRequest({ type: "vault:create", name })),
    selectVault: async (identity) =>
      confirmActivation(await sendRequest({ type: "vault:select", vaultId: identity.id })),
    async lockVault() {
      await sendRequest({ type: "vault:lock" });
      return resync();
    },
    async changeMasterPassword(current, next) {
      if (!handle) throw new Error("Open a vault to change the master password.");
      await handle.rewrapMasterPassword(current, next);
      return resync();
    },
    async saveLockSettings(settings) {
      return (await handle?.saveLockSettings(settings)) ?? null;
    },
    handle: () => handle,
    onCommit(listener) {
      listeners.add(listener);
      stopWorkerNotices ??= listenToWorker((notice) => {
        if (notice.type === "session:changed" || notice.type === "sync:changed") {
          void resync().catch(() => {});
        }
      });
      return () => {
        listeners.delete(listener);
        if (listeners.size === 0 && stopWorkerNotices) {
          stopWorkerNotices();
          stopWorkerNotices = undefined;
        }
      };
    },
    dispose() {
      if (stopWorkerNotices) {
        stopWorkerNotices();
        stopWorkerNotices = undefined;
      }
      listeners.clear();
      latest = undefined;
      void handle?.close();
      handle = null;
      status = emptyStatus();
    },
  };
}

/** The transport of this page: the worker inside the extension, the page elsewhere. */
export function vaultTransport(checkDeadline: () => void): VaultTransport {
  return isExtension ? workerVaultTransport() : localVaultTransport(checkDeadline);
}
