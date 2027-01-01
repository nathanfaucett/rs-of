import { goto } from "$app/navigation";
import { page } from "$app/state";
import { type VaultSessionStatus, vaultTransport } from "$lib/extension/transport";
import { errorMessage } from "$lib/shared/messages";
import { isExtension } from "$lib/shared/runtime";
import { returnPage, unlockPage } from "$lib/shared/state/return-page";
import { createInactivityLock, DEFAULT_LOCK_SETTINGS, type LockSettings } from "$lib/vault/lock";
import { clearCopiedSecret } from "$lib/vault/secrets/clipboard";
import {
  ACCOUNT_VAULT_REQUIRED,
  type AccountCredential,
  type AccountLink,
} from "$lib/vault/session";
import {
  LOCAL_IDENTITY_SUBJECT,
  OTHER_ACCOUNT_VAULT,
} from "$lib/vault/storage/local-shared-vaults";
import type { VaultHandleLike } from "$lib/vault/types";
import type { VaultIdentity } from "$lib/vault/vault";

type VaultState =
  | { status: "loading" | "setup" | "locked" }
  | { status: "error"; message: string }
  | { status: "select-vault"; vaults: VaultIdentity[] }
  | {
      status: "unlocked";
      vault: VaultHandleLike;
      generation: string;
      unlockId?: string;
      subject: string;
      lockSettings: LockSettings;
    };

let vaultState = $state<VaultState>({ status: "loading" });
let account = $state<string>();
let accountConflict = $state(false);
let lockRequest: Promise<void> | undefined;
let initialization: Promise<void> | undefined;
let stopSessionCommits: (() => void) | undefined;
let refreshRevision = 0;
let storageRequested = false;
const commitListeners = new Set<() => void>();
const vaultRetirementListeners = new Set<(vault: VaultHandleLike) => void>();
const inactivity = createInactivityLock(() => void lockVault());
const transport = vaultTransport(() => {
  if (inactivity.check()) throw new Error("Password Manager is locked. Unlock it to continue.");
});

function canSwitchVaults() {
  return vaultState.status === "unlocked";
}

function getVaultData() {
  if (vaultState.status !== "unlocked") return null;
  const { vault, subject, lockSettings } = vaultState;
  return { vault, subject, lockSettings, inactivity };
}

function retireVault() {
  if (vaultState.status !== "unlocked") return;
  const { vault } = vaultState;
  vaultState = { status: "loading" };
  for (const listener of vaultRetirementListeners) listener(vault);
}

function showSelection(status: VaultSessionStatus) {
  accountConflict = status.accountConflict ?? false;
  if (status.profileUnlocked) vaultState = { status: "select-vault", vaults: status.vaults };
  else vaultState = { status: status.hasMasterPassword ? "locked" : "setup" };
}

/** Asks the browser to keep the vaults. The answer never blocks a vault action. */
async function requestPersistentStorage() {
  if (storageRequested) return;
  storageRequested = true;
  try {
    if (!(await navigator.storage.persisted())) await navigator.storage.persist();
  } catch {
    // An unsupported browser keeps its default storage policy.
  }
}

function activate(status: VaultSessionStatus) {
  const vault = transport.handle();
  if (!status.unlocked || !vault || transport.status().generation !== status.generation) {
    throw new Error("The vault did not open. Try again.");
  }
  retireVault();
  accountConflict = status.accountConflict ?? false;
  vaultState = {
    status: "unlocked",
    vault,
    generation: status.generation,
    unlockId: status.unlockId,
    subject: status.unlocked.subject ?? LOCAL_IDENTITY_SUBJECT,
    lockSettings: status.lockSettings ?? DEFAULT_LOCK_SETTINGS,
  };
  void requestPersistentStorage();
}

function canOpenVault(identity: Pick<VaultIdentity, "subject">) {
  const subject = identity.subject ?? LOCAL_IDENTITY_SUBJECT;
  return isExtension || !account || subject === LOCAL_IDENTITY_SUBJECT || subject === account;
}

/** Whether this vault belongs to the signed-in account and can open here. */
function isAccountVault(identity: Pick<VaultIdentity, "subject">) {
  return (
    (identity.subject ?? LOCAL_IDENTITY_SUBJECT) !== LOCAL_IDENTITY_SUBJECT &&
    canOpenVault(identity)
  );
}

async function setAccount(next?: string) {
  if (next === account) return;
  const previous = account;
  account = next;
  await transport.setAccountScope?.(next);
  accountConflict = false;
  if (previous || (vaultState.status === "unlocked" && !canOpenVault(vaultState))) {
    await showVaultSelector();
  } else {
    await refreshVaultSelector();
  }
}

async function openVault(opening: Promise<VaultSessionStatus> | undefined) {
  if (!opening) throw new Error("This vault action is not available.");
  try {
    activate(await opening);
    // Replace the unlock page, because Back to it locks the vault.
    await goto(await returnPage(), { replaceState: page.route.id === "/" });
  } catch (cause) {
    await refreshVaultSelector().catch(() => {});
    throw cause;
  }
}

/** The vault that opens without a choice, because this session can open no other one. */
function onlyVault(): VaultIdentity | undefined {
  if (vaultState.status !== "select-vault" || accountConflict) return undefined;
  const [only, ...others] = vaultState.vaults.filter(canOpenVault);
  return others.length === 0 ? only : undefined;
}

/** Open the only vault. Read the list again, because restore can add vaults. */
async function openOnlyVault() {
  if (vaultState.status !== "select-vault") return;
  const status = await transport.refreshStatus();
  if (vaultState.status !== "select-vault") return;
  showSelection(status);
  const only = onlyVault();
  if (only) await openVault(transport.selectVault(only));
}

async function beginProfile(opening: Promise<VaultSessionStatus>) {
  watchSessionCommits();
  ++refreshRevision;
  const status = await opening;
  if (!status.profileUnlocked || transport.status().generation !== status.generation) {
    throw new Error("Password Manager was locked. Unlock it, then try again.");
  }
  if (!isExtension) inactivity.start(status.lockSettings ?? DEFAULT_LOCK_SETTINGS);
  showSelection(status);
}

async function saveLockSettings(settings: LockSettings): Promise<boolean> {
  const current = vaultState;
  if (current.status !== "unlocked" || inactivity.check()) return false;

  let confirmed: LockSettings | null;
  try {
    confirmed = await transport.saveLockSettings(settings);
  } catch (cause) {
    if (vaultState !== current) return false;
    throw cause;
  }
  if (!confirmed || vaultState !== current || inactivity.check()) return false;

  if (!isExtension) inactivity.start(confirmed);
  current.lockSettings = confirmed;
  return true;
}

function showVaultSelector() {
  if (lockRequest) return lockRequest;
  ++refreshRevision;
  inactivity.stop();
  void clearCopiedSecret();
  retireVault();
  vaultState = { status: "loading" };
  lockRequest = transport
    .lockVault()
    .then(showSelection)
    .catch((cause: unknown) => {
      vaultState = {
        status: "error",
        message: errorMessage(cause, "Could not load your vaults. Try again."),
      };
    })
    .finally(() => {
      lockRequest = undefined;
    });
  return lockRequest;
}

async function lockVault() {
  await showVaultSelector();
  await goto(unlockPage(), { replaceState: true });
}

async function refreshVaultSelector() {
  if (lockRequest || vaultState.status === "loading") return;
  const revision = ++refreshRevision;
  const current = vaultState;
  const status = await transport.refreshStatus();
  if (revision !== refreshRevision || current !== vaultState) return;
  accountConflict = status.accountConflict ?? false;
  if (current.status !== "unlocked") showSelection(status);
}

/** Refresh the selector and invalidate decrypted item snapshots after a commit. */
function refreshAfterCommit() {
  if (isExtension) {
    const status = transport.status();
    if (lockRequest || vaultState.status === "loading" || vaultState.status === "error") return;
    if (vaultState.status === "unlocked") {
      if (vaultState.generation !== status.generation || !status.unlocked) {
        if (status.unlocked && status.unlockId && status.unlockId === vaultState.unlockId) {
          activate(status);
        } else {
          retireVault();
          showSelection(status);
          void goto(unlockPage(), { replaceState: true });
        }
        return;
      }
    } else {
      showSelection(status);
    }
  } else if (vaultState.status === "unlocked") {
    vaultState.vault.invalidateItemsCache();
  } else {
    void refreshVaultSelector().catch((cause: unknown) => {
      console.error("Could not refresh vaults after commit", cause);
    });
  }
  for (const listener of commitListeners) listener();
}

function watchSessionCommits() {
  stopSessionCommits ??= transport.onCommit(refreshAfterCommit);
}

function init() {
  if (!initialization) {
    initialization = (async () => {
      watchSessionCommits();
      await transport.start();
      const status = transport.status();
      if (status.unlocked) {
        activate(status);
        if (!page.route.id?.startsWith("/(app)/")) {
          await goto(await returnPage(), { replaceState: true });
        }
      } else {
        showSelection(status);
      }
    })().catch((cause: unknown) => {
      initialization = undefined;
      vaultState = {
        status: "error",
        message: errorMessage(cause, "Could not open your vaults. Try again."),
      };
    });
  }
  return initialization;
}

function dispose() {
  ++refreshRevision;
  stopSessionCommits?.();
  stopSessionCommits = undefined;
  inactivity.stop();
  retireVault();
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
  get accountConflict() {
    return accountConflict;
  },
  get hasOnlyVault() {
    return onlyVault() !== undefined;
  },
  get profileUnlocked() {
    return vaultState.status === "unlocked" || vaultState.status === "select-vault";
  },
  setupMasterPassword: (password: string) => beginProfile(transport.setupMasterPassword(password)),
  unlockProfile: (password: string) => beginProfile(transport.unlockProfile(password)),
  createVault: (name: string) => openVault(transport.createVault(name)),
  createAccountVault: (name: string, credential: AccountCredential) =>
    openVault(transport.createAccountVault?.(name, credential)),
  linkLocalVault: (prepare: AccountLink) => openVault(transport.linkLocalVault?.(prepare)),
  async changeMasterPassword(current: string, next: string) {
    const result = await transport.changeMasterPassword?.(current, next);
    if (!result) throw new Error("Password changes are not available on this device.");
    accountConflict = result.accountConflict ?? false;
  },
  canSwitchVaults,
  captureAccountIdentity(scope: string) {
    if (getVaultData()?.subject !== scope) throw new Error(ACCOUNT_VAULT_REQUIRED);
    const captured = transport.captureAccountIdentity?.(scope);
    if (!captured) throw new Error("Sharing is not available on this device.");
    return captured;
  },
  canOpenVault,
  isAccountVault,
  setAccount,
  refreshVaultSelector,
  async selectVault(identity: VaultIdentity) {
    if (!canOpenVault(identity)) throw new Error(OTHER_ACCOUNT_VAULT);
    await openVault(transport.selectVault(identity));
  },
  openOnlyVault,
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
  checkSession(activity = false) {
    if (isExtension) return transport.checkSession?.(activity);
    if (activity) inactivity.activity();
    else inactivity.check();
    return undefined;
  },
  refreshVaults: () => transport.refreshVaults(),
  dispose,
};
