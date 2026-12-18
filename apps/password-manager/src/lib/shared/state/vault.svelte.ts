import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { type VaultSessionStatus, vaultTransport } from "$lib/extension/transport";
import { isExtension } from "$lib/shared/runtime";
import { createInactivityLock, DEFAULT_LOCK_SETTINGS, type LockSettings } from "$lib/vault/lock";
import type { VaultHandleLike } from "$lib/vault/types";
import type { VaultIdentity } from "$lib/vault/vault";

type VaultState =
  | { status: "loading" }
  | { status: "error"; message: string }
  | { status: "select-vault"; vaults: VaultIdentity[] }
  | { status: "create-vault" }
  | { status: "restore-vault" }
  | { status: "unlock-vault"; identity: VaultIdentity }
  | {
      status: "unlocked";
      vault: VaultHandleLike;
      generation: string;
      lockSettings: LockSettings;
      inactivity: ReturnType<typeof createInactivityLock>;
    };

let vaultState = $state<VaultState>({ status: "loading" });
let session = 0;
let vaultListRefresh = 0;
const commitListeners = new Set<() => void>();
const vaultRetirementListeners = new Set<(vault: VaultHandleLike) => void>();
let selector: Promise<void> | null = null;
let initialization: Promise<void> | undefined;
let stopSessionCommits: (() => void) | undefined;
const transport = vaultTransport();

function getVaultData() {
  if (vaultState.status === "unlocked") {
    return {
      vault: vaultState.vault,
      lockSettings: vaultState.lockSettings,
      inactivity: vaultState.inactivity,
    };
  }
  return null;
}

/** Clears the decrypted view and stops its deadline, without closing the session. */
function retireVault() {
  const previous = vaultState;
  if (previous.status !== "unlocked") return;
  vaultState = { status: "loading" };
  previous.inactivity.stop();
  for (const listener of vaultRetirementListeners) listener(previous.vault);
}

function activate(status: VaultSessionStatus) {
  retireVault();
  const vault = transport.handle();
  const settings = status.lockSettings ?? DEFAULT_LOCK_SETTINGS;
  if (!status.unlocked || !vault || transport.status().generation !== status.generation) {
    throw new Error("The vault did not unlock.");
  }
  const owner = ++session;
  const inactivity = createInactivityLock(() => {
    if (session === owner && vaultState.status === "unlocked") void lockVault();
  });
  vaultState = {
    status: "unlocked",
    vault,
    generation: status.generation,
    lockSettings: settings,
    inactivity,
  };
  if (!isExtension) inactivity.start(settings);
}

async function createVault(password: string, name: string) {
  watchSessionCommits();
  const status = await transport.createVault(password, name);
  activate(status);
  await goto(resolve("/vault"));
}

async function unlockExistingVault(password: string, identity: VaultIdentity) {
  watchSessionCommits();
  const status = await transport.unlockVault(password, identity);
  activate(status);
  await goto(resolve("/vault"));
}

async function saveLockSettings(settings: LockSettings): Promise<boolean> {
  const current = vaultState;
  if (current.status !== "unlocked" || current.inactivity.check()) return false;

  let confirmed: LockSettings | null;
  try {
    confirmed = await transport.saveLockSettings(settings);
  } catch (cause) {
    if (vaultState !== current) return false;
    throw cause;
  }
  if (!confirmed || vaultState !== current || current.inactivity.check()) return false;

  if (!isExtension) current.inactivity.start(confirmed);
  current.lockSettings = confirmed;
  return true;
}

async function lockVault() {
  const request = ++session;
  try {
    retireVault();
    const status = await transport.lockVault();
    if (request !== session || vaultState.status !== "loading") return;
    vaultState = { status: "select-vault", vaults: status.vaults };
  } catch (cause) {
    if (request !== session || vaultState.status !== "loading") return;
    vaultState = {
      status: "error",
      message: cause instanceof Error ? cause.message : "Failed to load vaults.",
    };
  }
  if (
    request === session &&
    (vaultState.status === "select-vault" || vaultState.status === "error")
  )
    await goto(resolve("/"));
}

async function showVaultSelector() {
  if (selector !== null) return selector;
  ++session;
  selector = (async () => {
    try {
      retireVault();
      const vaults = (await transport.lockVault()).vaults;
      vaultState = { status: "select-vault", vaults };
    } catch (cause) {
      vaultState = {
        status: "error",
        message: cause instanceof Error ? cause.message : "Failed to load vaults.",
      };
    } finally {
      selector = null;
    }
  })();
  return selector;
}

async function refreshVaultSelector() {
  const previous = vaultState;
  if (previous.status !== "select-vault" && previous.status !== "loading") return;
  const refresh = ++vaultListRefresh;
  await Promise.all([selector]);
  if (refresh !== vaultListRefresh || vaultState.status !== "select-vault") return;
  const current = vaultState;
  const vaults = await transport.refreshVaults();
  if (refresh === vaultListRefresh && vaultState === current) {
    vaultState = { status: "select-vault", vaults };
  }
}

/** Clears the snapshot cache and refreshes the selector after a commit. */
function refreshAfterCommit() {
  if (
    isExtension &&
    vaultState.status === "unlocked" &&
    (!transport.status().unlocked || vaultState.generation !== transport.status().generation)
  ) {
    ++session;
    retireVault();
    vaultState = { status: "select-vault", vaults: transport.status().vaults };
    void goto(resolve("/"));
    return;
  }
  if (!isExtension && vaultState.status === "unlocked") vaultState.vault.invalidateItemsCache();
  for (const listener of commitListeners) listener();
  void refreshVaultSelector().catch((cause: unknown) => {
    console.error("Could not refresh vaults after commit", cause);
  });
}

function watchSessionCommits() {
  stopSessionCommits ??= transport.onCommit(() => refreshAfterCommit());
}

async function init() {
  if (!initialization) {
    initialization = (async () => {
      watchSessionCommits();
      await transport.start();
      const status = transport.status();
      if (status.unlocked) {
        activate(status);
        // Another surface of this browser already holds the session open.
        if (location.pathname !== resolve("/vault")) await goto(resolve("/vault"));
      } else {
        vaultState = { status: "select-vault", vaults: status.vaults };
      }
    })().catch((cause: unknown) => {
      initialization = undefined;
      vaultState = {
        status: "error",
        message: cause instanceof Error ? cause.message : "Failed to open vaults.",
      };
    });
  }
  return initialization;
}

function dispose() {
  stopSessionCommits?.();
  stopSessionCommits = undefined;
  commitListeners.clear();
  vaultRetirementListeners.clear();
  transport.dispose();
  initialization = undefined;
  vaultState = { status: "loading" };
}

export const vaultStateModule = {
  get state() {
    return vaultState;
  },
  set state(value: VaultState) {
    vaultState = value;
  },
  get vaultData() {
    return getVaultData();
  },
  createVault,
  unlockExistingVault,
  saveLockSettings,
  lockVault,
  showVaultSelector,
  subscribeToCommits(listener: () => void) {
    commitListeners.add(listener);
    return () => commitListeners.delete(listener);
  },
  subscribeToVaultRetirements(listener: (vault: VaultHandleLike) => void) {
    vaultRetirementListeners.add(listener);
    return () => vaultRetirementListeners.delete(listener);
  },
  init,
  watchSessionCommits,
  checkSession: (activity = false) => transport.checkSession?.(activity),
  refreshVaults: () => transport.refreshVaults(),
  prepareRestore: (password: string, backup: string) => transport.prepareRestore(password, backup),
  confirmRestore: () => transport.confirmRestore(),
  dispose,
};
