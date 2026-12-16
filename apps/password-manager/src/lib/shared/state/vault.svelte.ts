import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { createInactivityLock, type LockSettings } from "$lib/vault/lock";
import { localVaultDatabaseNames } from "$lib/vault/storage/local-databases";
import { openVaultDatabase } from "$lib/vault/storage/shared-database";
import { PRIMARY_VAULT_DATABASE_NAME } from "$lib/vault/storage/vault-format";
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
let vaultListRefresh = 0;
const commitListeners = new Set<() => void>();
const vaultRetirementListeners = new Set<(vault: VaultHandleLike) => void>();
let selector: Promise<void> | null = null;
const commitDatabases = new Map<string, Awaited<ReturnType<typeof openVaultDatabase>>>();
let stopCommitListeners: Array<() => void> = [];
let initialization: Promise<void> | undefined;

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

function retireVaultViews(vault: VaultHandleLike) {
  for (const listener of vaultRetirementListeners) listener(vault);
}

function activateVault(vault: VaultHandleLike, lockSettings: LockSettings) {
  if (vaultState.status === "unlocked") {
    const previous = vaultState;
    previous.inactivity.stop();
    retireVaultViews(previous.vault);
    void previous.vault.close();
  }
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
  await openCommitDatabases();
  const settings = await vault.loadLockSettings();
  if (request !== session) {
    await vault.close();
    return;
  }
  activateVault(vault, settings);
  await goto(resolve("/vault"));
}

async function unlockExistingVault(password: string, identity: VaultIdentity) {
  const request = session;
  const vault = await unlockVault(password, identity);
  await openCommitDatabases();
  let activated = false;
  try {
    if (request !== session) return;
    const settings = await vault.loadLockSettings();
    if (request !== session) return;
    activateVault(vault, settings);
    activated = true;
    await goto(resolve("/vault"));
  } finally {
    if (!activated) await vault.close();
  }
}

async function saveLockSettings(settings: LockSettings): Promise<boolean> {
  const current = vaultState;
  if (current.status !== "unlocked" || current.inactivity.check()) return false;

  let confirmed: LockSettings;
  try {
    confirmed = await current.vault.saveLockSettings(settings);
  } catch (cause) {
    if (vaultState !== current) return false;
    throw cause;
  }
  if (vaultState !== current || current.inactivity.check()) return false;

  current.inactivity.start(confirmed);
  current.lockSettings = confirmed;
  return true;
}

async function retireVault() {
  const previous = vaultState;
  vaultState = { status: "loading" };
  if (previous.status === "unlocked") {
    previous.inactivity.stop();
    retireVaultViews(previous.vault);
    await previous.vault.close();
  }
}

async function lockVault() {
  const request = ++session;
  try {
    await retireVault();
    if (request !== session || vaultState.status !== "loading") return;
    const vaults = await listVaults();
    if (request !== session || vaultState.status !== "loading") return;
    vaultState = { status: "select-vault", vaults };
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
      await retireVault();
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
  const refresh = ++vaultListRefresh;
  await Promise.all([selector]);
  if (refresh !== vaultListRefresh || vaultState.status !== "select-vault") return;
  const current = vaultState;
  const vaults = await listVaults();
  if (refresh === vaultListRefresh && vaultState === current) {
    vaultState = { status: "select-vault", vaults };
  }
}

/** Every local vault database reports its own commits; no database spans two vaults. */
async function openCommitDatabases() {
  const names = new Set([PRIMARY_VAULT_DATABASE_NAME, ...(await localVaultDatabaseNames())]);
  for (const databaseName of names) {
    if (commitDatabases.has(databaseName)) continue;
    const database = await openVaultDatabase(databaseName);
    // A pristine database must report the first remote restore too.
    commitDatabases.set(databaseName, database);
    stopCommitListeners.push(database.onCommit(refreshAfterCommit));
  }
}

/** Refreshes the selector and the rendered view after a commit to the unlocked vault. */
function refreshAfterCommit() {
  if (vaultState.status === "unlocked") vaultState.vault.invalidateItemsCache();
  for (const listener of commitListeners) listener();
  void refreshVaultSelector().catch((cause: unknown) => {
    console.error("Could not refresh vaults after commit", cause);
  });
}

async function init() {
  if (!initialization) {
    initialization = (async () => {
      await openCommitDatabases();
      await showVaultSelector();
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
  for (const stop of stopCommitListeners) stop();
  stopCommitListeners = [];
  for (const database of commitDatabases.values()) database.close();
  commitDatabases.clear();
  initialization = undefined;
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
  dispose,
};
