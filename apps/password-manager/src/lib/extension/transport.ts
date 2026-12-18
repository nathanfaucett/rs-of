import { isExtension } from "$lib/shared/runtime";
import type { LockSettings } from "$lib/vault/lock";
import { VaultSession, type VaultSessionStatus } from "$lib/vault/session";
import type { VaultHandleLike } from "$lib/vault/types";
import type { VaultIdentity } from "$lib/vault/vault";
import { listenToWorker, sendRequest, workerVaultHandle } from "./client";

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
  lockVault(): Promise<VaultSessionStatus>;
  /** Validates an encrypted backup and its password without writing anything. */
  prepareRestore(
    password: string,
    backup: string
  ): Promise<{ id: string; label: string; recordCount: number }>;
  /** Applies the validated backup and returns the restored vault identity. */
  confirmRestore(): Promise<VaultIdentity>;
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
export function localVaultTransport(): VaultTransport {
  const session = new VaultSession();
  let status: VaultSessionStatus = { vaults: [], unlocked: null, lockSettings: null };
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
    async lockVault() {
      status = await session.lockVault();
      return status;
    },
    async prepareRestore(password, backup) {
      const prepared = await session.prepareRestore(password, backup);
      return { id: prepared.id, label: prepared.label, recordCount: prepared.recordCount };
    },
    confirmRestore: () => session.confirmRestore(),
    saveLockSettings: (settings) => session.saveLockSettings(settings),
    handle: () => session.handle(),
    onCommit: (listener) => session.subscribeToCommits(listener),
    dispose: () => session.dispose(),
  };
}

/** The session of the background service worker, for every extension page. */
export function workerVaultTransport(): VaultTransport {
  let status: VaultSessionStatus = { vaults: [], unlocked: null, lockSettings: null };
  let handle: VaultHandleLike | null = null;
  const listeners = new Set<() => void>();
  let revision = 0;
  let stopWorkerNotices: (() => void) | undefined;

  async function adopt(next: VaultSessionStatus): Promise<VaultSessionStatus> {
    revision++;
    status = next;
    handle = next.unlocked ? workerVaultHandle(next.unlocked) : null;
    for (const listener of listeners) listener();
    return status;
  }

  /** Reads the session again and reports a change only when the state moved. */
  async function resync(): Promise<VaultSessionStatus> {
    const request = ++revision;
    const next = await sendRequest({ type: "session:status" });
    if (request !== revision) return status;
    if (next.unlocked?.id !== status.unlocked?.id) return adopt(next);
    status = next;
    for (const listener of listeners) listener();
    return status;
  }

  return {
    async start() {
      status = await sendRequest({ type: "session:status" });
      handle = status.unlocked ? workerVaultHandle(status.unlocked) : null;
    },
    async checkSession(activity) {
      if (!handle) return;
      if (activity && (await sendRequest({ type: "session:activity" })).unlocked) return;
      await resync();
    },
    status: () => status,
    async refreshVaults() {
      const vaults = (await sendRequest({ type: "session:status" })).vaults;
      status = { ...status, vaults };
      return vaults;
    },
    createVault: async (password, name) =>
      adopt(await sendRequest({ type: "vault:create", password, name })),
    unlockVault: async (password, identity) =>
      adopt(await sendRequest({ type: "vault:unlock", password, vaultId: identity.id })),
    lockVault: async () => adopt(await sendRequest({ type: "vault:lock" })),
    prepareRestore: async (password, backup) => {
      const prepared = await sendRequest({ type: "vault:prepareRestore", password, backup });
      return { id: prepared.id, label: prepared.label, recordCount: prepared.recordCount };
    },
    async confirmRestore() {
      const restored = await sendRequest({ type: "vault:restore" });
      await adopt({ vaults: restored.vaults, unlocked: null, lockSettings: null });
      return restored.restored;
    },
    async saveLockSettings(settings) {
      const answer = await sendRequest({ type: "vault:saveLockSettings", settings });
      return answer.applied ? answer.settings : null;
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
      handle = null;
      status = { vaults: [], unlocked: null, lockSettings: null };
    },
  };
}

/** The transport of this page: the worker inside the extension, the page elsewhere. */
export function vaultTransport(): VaultTransport {
  return isExtension ? workerVaultTransport() : localVaultTransport();
}
