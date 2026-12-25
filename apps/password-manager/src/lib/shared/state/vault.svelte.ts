import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { type VaultSessionStatus, vaultTransport } from "$lib/extension/transport";
import { isExtension } from "$lib/shared/runtime";
import { createInactivityLock, DEFAULT_LOCK_SETTINGS, type LockSettings } from "$lib/vault/lock";
import type { AccountCredential, AccountLink } from "$lib/vault/session";
import { LOCAL_IDENTITY_SUBJECT } from "$lib/vault/storage/local-shared-vaults";
import type { VaultHandleLike } from "$lib/vault/types";
import type { VaultIdentity } from "$lib/vault/vault";

type VaultState =
  | { status: "loading" }
  | { status: "error"; message: string }
  | { status: "select-vault"; vaults: VaultIdentity[] }
  | { status: "create-vault" }
  | { status: "unlock-vault"; identity: VaultIdentity }
  | {
      status: "unlocked";
      vault: VaultHandleLike;
      generation: string;
      unlockId?: string;
      switchable: boolean;
      subject: string;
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
const transport = vaultTransport(() => {
  if (getVaultData()?.inactivity.check()) throw new Error("The session is locked.");
});

function canSwitchVaults() {
  return !isExtension && vaultState.status === "unlocked" && vaultState.switchable;
}

function getVaultData() {
  if (vaultState.status === "unlocked") {
    return {
      vault: vaultState.vault,
      subject: vaultState.subject,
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

function activate(status: VaultSessionStatus, keepSession = false) {
  const previous = keepSession ? getVaultData() : null;
  if (!previous) retireVault();
  const vault = transport.handle();
  const settings = status.lockSettings ?? DEFAULT_LOCK_SETTINGS;
  if (!status.unlocked || !vault || transport.status().generation !== status.generation) {
    throw new Error("The vault did not unlock.");
  }
  const inactivity = previous?.inactivity ?? createInactivityLock(() => void lockVault());
  ++session;
  if (previous) {
    for (const listener of vaultRetirementListeners) listener(previous.vault);
  }
  vaultState = {
    status: "unlocked",
    vault,
    generation: status.generation,
    unlockId: status.unlockId,
    subject: status.unlocked.subject ?? LOCAL_IDENTITY_SUBJECT,
    switchable: !isExtension,
    lockSettings: settings,
    inactivity,
  };
  if (!isExtension && !previous) inactivity.start(settings);
}

let account = $state<string>();

type VaultOwner = Pick<VaultIdentity, "subject">;

function isLocal(identity: VaultOwner) {
  return (identity.subject ?? LOCAL_IDENTITY_SUBJECT) === LOCAL_IDENTITY_SUBJECT;
}

function canOpenVault(identity: VaultOwner) {
  return isExtension || !account || isLocal(identity) || identity.subject === account;
}

async function setAccount(next?: string) {
  if (next === account) return;
  const previous = account;
  account = next;
  const current = vaultState;
  // Late verification of the same account must not cancel an offline unlock.
  if (
    previous ||
    (current.status === "unlock-vault" && !canOpenVault(current.identity)) ||
    (current.status === "unlocked" &&
      !canOpenVault({
        subject: current.subject,
      }))
  ) {
    await showVaultSelector();
  }
}

async function createAccountVault(name: string, credential: AccountCredential) {
  watchSessionCommits();
  const status = await transport.createAccountVault?.(name, credential);
  if (!status) throw new Error("Account vault creation is not available.");
  activate(status);
  await goto(resolve("/vault"));
}

async function linkLocalVault(prepare: AccountLink) {
  const status = await transport.linkLocalVault?.(prepare);
  if (!status) throw new Error("Account linking is not available.");
  activate(status);
  await goto(resolve("/vault"));
}

async function createVault(password: string, name: string) {
  watchSessionCommits();
  const status = await transport.createVault(password, name);
  activate(status);
  await goto(resolve("/vault"));
}

async function unlockExistingVault(password: string, identity: VaultIdentity) {
  watchSessionCommits();
  if (!canOpenVault(identity)) throw new Error("This vault belongs to another account.");
  const status = await transport.unlockVault(password, identity);
  activate(status);
  await goto(resolve("/vault"));
}

async function switchLocalVault(target: string | VaultIdentity) {
  if (!canSwitchVaults()) throw new Error("Unlock Password Manager first.");
  if (
    typeof target !== "string" &&
    (!canOpenVault(target) ||
      (target.subject ?? LOCAL_IDENTITY_SUBJECT) !== getVaultData()?.subject)
  ) {
    throw new Error("This vault uses a different identity.");
  }
  const owner = session;
  const status = await (typeof target === "string"
    ? transport.createLocalVault?.(target)
    : transport.selectLocalVault?.(target));
  if (!status || owner !== session || !canSwitchVaults()) throw new Error("The session changed.");
  activate(status, true);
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
    const status = transport.status();
    if (status.unlocked && status.unlockId && status.unlockId === vaultState.unlockId) {
      activate(status);
      return;
    }
    ++session;
    retireVault();
    vaultState = { status: "select-vault", vaults: status.vaults };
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
  retireVault();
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
  createAccountVault,
  linkLocalVault,
  canSwitchVaults,
  captureAccountIdentity(scope: string) {
    if (getVaultData()?.subject !== scope) throw new Error("Unlock an account vault first.");
    const captured = transport.captureAccountIdentity?.(scope);
    if (!captured) throw new Error("Sharing is not available on this device.");
    return captured;
  },
  canOpenVault,
  setAccount,
  refreshVaultSelector,
  switchLocalVault,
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
  dispose,
};
