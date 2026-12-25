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
  createVault(password: string, name: string): Promise<VaultSessionStatus>;
  unlockVault(password: string, identity: VaultIdentity): Promise<VaultSessionStatus>;
  captureAccountIdentity?(scope: string): ReturnType<VaultSession["captureAccountIdentity"]>;
  createAccountVault?(name: string, credential: AccountCredential): Promise<VaultSessionStatus>;
  linkLocalVault?(prepare: AccountLink): Promise<VaultSessionStatus>;
  createLocalVault?(name: string): Promise<VaultSessionStatus>;
  selectLocalVault?(identity: VaultIdentity): Promise<VaultSessionStatus>;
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

/** The session of this page, for the web application, which has no worker. */
export function localVaultTransport(checkDeadline: () => void): VaultTransport {
  const session = new VaultSession(checkDeadline);
  let status: VaultSessionStatus = {
    generation: "",
    vaults: [],
    unlocked: null,
    lockSettings: null,
  };
  return {
    async start() {
      await session.start();
      status = await session.status();
    },
    status: () => status,
    refreshVaults: async () => {
      const vaults = await session.refreshVaults();
      status = { ...status, vaults };
      return vaults;
    },
    async createVault(password, name) {
      status = await session.createVault(password, name);
      return status;
    },
    async unlockVault(password, identity) {
      status = await session.unlockVault(password, identity);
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
    async createLocalVault(name) {
      status = await session.createLocalVault(name);
      return status;
    },
    async selectLocalVault(identity) {
      status = await session.selectLocalVault(identity);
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
  let status: VaultSessionStatus = {
    generation: "",
    vaults: [],
    unlocked: null,
    lockSettings: null,
  };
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
    adopt({ ...status, unlocked: null, lockSettings: null });
    void resync().catch(() => {});
  }

  function resync(): Promise<VaultSessionStatus> {
    const request = sendRequest({ type: "session:status" }).then(
      (next): VaultSessionStatus | Promise<VaultSessionStatus> =>
        latest === request ? adopt(next) : (latest ?? status),
      (error: unknown): VaultSessionStatus | Promise<VaultSessionStatus> => {
        if (latest !== request) return latest ?? status;
        if (handle) adopt({ ...status, unlocked: null, lockSettings: null });
        throw error;
      }
    );
    latest = request;
    return request;
  }

  async function confirmActivation(result: VaultSessionStatus) {
    const current = await resync();
    if (current.generation !== result.generation || !current.unlocked) {
      throw new Error(StaleSessionError);
    }
    return current;
  }

  return {
    async start() {
      await resync();
    },
    async checkSession(activity) {
      const owner = binding();
      if (!owner) return;
      if (activity) {
        try {
          await sendRequest({ type: "session:activity", binding: owner });
          return;
        } catch (error) {
          if (error instanceof Error && error.message === StaleSessionError) stale(owner);
        }
      }
      await resync();
    },
    status: () => status,
    async refreshVaults() {
      return (await sendRequest({ type: "session:status" })).vaults;
    },
    createVault: async (password, name) =>
      confirmActivation(await sendRequest({ type: "vault:create", password, name })),
    unlockVault: async (password, identity) =>
      confirmActivation(
        await sendRequest({ type: "vault:unlock", password, vaultId: identity.id })
      ),
    async lockVault() {
      await sendRequest({ type: "vault:lock" });
      return resync();
    },
    async saveLockSettings(settings) {
      return (await handle?.saveLockSettings(settings)) ?? null;
    },
    handle: () => handle,
    onCommit(listener) {
      listeners.add(listener);
      stopWorkerNotices ??= listenToWorker((notice) => {
        if (notice.type === "session:changed") void resync().catch(() => {});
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
      status = { generation: "", vaults: [], unlocked: null, lockSettings: null };
    },
  };
}

/** The transport of this page: the worker inside the extension, the page elsewhere. */
export function vaultTransport(checkDeadline: () => void): VaultTransport {
  return isExtension ? workerVaultTransport() : localVaultTransport(checkDeadline);
}
