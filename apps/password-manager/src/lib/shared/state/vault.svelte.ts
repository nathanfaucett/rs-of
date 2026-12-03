import { goto } from "$app/navigation";
import { createInactivityLock, type LockSettings } from "$lib/vault/lock";
import type { VaultHandleLike } from "$lib/vault/types";
import {
  createVault as createVaultHandle,
  listVaults,
  unlockVault,
  type VaultIdentity,
} from "$lib/vault/vault";

type VaultState =
  | { status: "loading" }
  | { status: "error"; message: string }
  | { status: "locked" }
  | { status: "select-vault"; vaults: VaultIdentity[] }
  | { status: "create-vault" }
  | { status: "restore-vault" }
  | { status: "unlock-vault"; identity: VaultIdentity }
  | {
      status: "unlocked";
      vault: VaultHandleLike;
      lockSettings: LockSettings;
      inactivity: ReturnType<typeof createInactivityLock>;
    };

let vaultState = $state<VaultState>({ status: "loading" });
let session = 0;
const syncListeners = new Set<() => void>();
let selector: Promise<void> | null = null;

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

function activateVault(vault: VaultHandleLike, lockSettings: LockSettings) {
  if (vaultState.status === "unlocked") vaultState.inactivity.stop();
  const owner = ++session;
  const inactivity = createInactivityLock(() => {
    if (session === owner && vaultState.status === "unlocked") void lockVault();
  });
  vaultState = { status: "unlocked", vault, lockSettings, inactivity };
  inactivity.start(lockSettings);
}

async function createVault(password: string, name: string) {
  const request = session;
  const vault = await createVaultHandle(password, name.trim());
  const settings = await vault.loadLockSettings();
  if (request !== session) {
    await vault.close();
    return;
  }
  activateVault(vault, settings);
  await goto("/vault");
}

async function unlockExistingVault(password: string, { id }: VaultIdentity) {
  const request = session;
  const vault = await unlockVault(password, id);
  let activated = false;
  try {
    if (request !== session) return;
    const settings = await vault.loadLockSettings();
    if (request !== session) return;
    activateVault(vault, settings);
    activated = true;
    await goto("/vault");
  } finally {
    if (!activated) await vault.close();
  }
}

async function saveLockSettings(settings: LockSettings): Promise<boolean> {
  const current = vaultState;
  if (current.status !== "unlocked" || current.inactivity.check()) return false;

  const confirmed = await current.vault.saveLockSettings(settings);
  if (vaultState !== current || current.inactivity.check()) return false;

  current.inactivity.start(confirmed);
  current.lockSettings = confirmed;
  return true;
}

async function retireVault(status: "locked" | "loading") {
  const previous = vaultState;
  vaultState = { status };
  if (previous.status === "unlocked") {
    previous.inactivity.stop();
    await previous.vault.close();
  }
}

async function lockVault() {
  const request = ++session;
  await retireVault("locked");
  if (request === session && vaultState.status === "locked") await goto("/");
}

async function showVaultSelector() {
  if (selector !== null) return selector;
  ++session;
  selector = (async () => {
    try {
      await retireVault("loading");
      const vaults = await listVaults();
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
  await Promise.all([selector]);
  if (vaultState.status !== "select-vault") return;
  const current = vaultState;
  const vaults = await listVaults();
  if (vaultState === current) vaultState = { status: "select-vault", vaults };
}

async function init() {
  await showVaultSelector();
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
  subscribeToSync(listener: () => void) {
    syncListeners.add(listener);
    return () => syncListeners.delete(listener);
  },
  refreshAfterSync() {
    for (const listener of syncListeners) listener();
    void refreshVaultSelector().catch((cause: unknown) => {
      console.error("Could not refresh vaults after sync", cause);
    });
  },
  init,
};
