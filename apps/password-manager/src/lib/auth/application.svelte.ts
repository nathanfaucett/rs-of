import {
  type ApplicationSdk,
  type ApplicationSyncStatus,
  checkNodeHealth,
  createBrowserApplicationSdk,
  type DeviceSync,
  type DeviceSyncStatus,
  defaultSignalingUrl,
  NodeSetupRequiredError,
  type PeerRoom,
  parseStunServers,
  type ScopedStorage,
  type SyncedStores,
} from "@ofsdk/sdk";
import { DatabaseOperationError } from "@ofsdk/storage-client";
import { deviceChannelStatus, unifiedSignalingUrl } from "@ofsdk/ui";
import { resolve } from "$app/paths";
import { env } from "$env/dynamic/public";
import { app } from "$lib/app";
import {
  claimMemberGrant,
  type InviteView,
  listInvites,
  submitMemberPublicKey,
  toInviteView,
} from "$lib/auth/invites";
import {
  createMemberGrant,
  listMemberGrants,
  type MemberGrant,
  type MemberView,
  memberResourceId,
  mergeMembers,
  revokeMemberGrant,
  toMemberView,
  wrapMemberKeys,
} from "$lib/auth/members";
import {
  clearNodeOrigin,
  loadNodeOrigin,
  nodeOrigin as resolveNodeOrigin,
  saveNodeOrigin,
} from "$lib/auth/node-origin";
import { requirePristineVault, roomDatabase, roomVault } from "$lib/devices/room-vault";
import { listenToWorker, sendRequest } from "$lib/extension/client";
import { errorMessage, syncErrorMessage } from "$lib/shared/messages";
import { isExtension } from "$lib/shared/runtime";
import { notifications } from "$lib/shared/state/notifications.svelte";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import {
  openUserIdentity,
  readUserIdentity,
  type UserIdentityRecord,
  userIdentityDatabaseName,
  writeUserIdentity,
} from "$lib/user-identity";
import { accountVault, restoreAccountVault } from "$lib/vault/storage/account-vaults";
import { localVaultDatabaseNames } from "$lib/vault/storage/local-databases";
import {
  LOCAL_IDENTITY_SUBJECT,
  readSharedVaultBinding,
} from "$lib/vault/storage/local-shared-vaults";
import { openVaultDatabase } from "$lib/vault/storage/shared-database";
import {
  isVaultDatabaseName,
  PRIMARY_VAULT_DATABASE_NAME,
  vaultDatabaseName,
} from "$lib/vault/storage/vault-format";
import { joinSharedVault, listVaults, type VaultIdentity } from "$lib/vault/vault";
import { openSyncDatabase } from "./sync-databases";

type Attachment = ReturnType<ApplicationSdk["attachSqlDatabase"]>;
type Database = Awaited<ReturnType<typeof openVaultDatabase>>;
type Status = "idle" | "connecting" | "syncing" | "synced" | "error";
type Connection = {
  generation: number;
  databaseName: string;
  /** The shared Resource this database synchronizes with, instead of its creation key. */
  resourceId?: string;
  database?: Database;
  attachment?: Attachment;
  attaching?: Promise<void>;
};
type SyncChannels = { devices: boolean; server: boolean };
/** The vault these member views belong to. The unlock state is not part of the scope. */
type MemberScope = {
  vaultId: string;
  databaseName: string;
  entries: MemberView[];
};

let deviceStatus = $state.raw<DeviceSyncStatus | undefined>(undefined);
let sdkPromise: Promise<ApplicationSdk> | undefined;
let startup: Promise<void> | undefined;
let startupSettled = $state(false);
const connections = new Map<string, Connection>();
const joinExchanges = new Map<string, () => void>();
let pendingReleases: Connection[] = [];
let sessionCleanup: Promise<void> = Promise.resolve();
let authenticated = $state(false);
/** Undefined until the extension worker answers. */
let workerAuthenticated = $state<boolean>();
let workerListening = false;

async function readWorkerSync() {
  const status = await sendRequest({ type: "sync:status" });
  workerAuthenticated = status.signedIn;
  statuses = status.statuses;
  syncErrors = status.errors;
}
let sessionSubject = $state<string | undefined>(undefined);
let accountScope = $state<string | undefined>();
let accountRestore = $state<"checking" | "ready" | "error">("checking");
let identityResource: { name: string; id: string } | undefined;
let catalogRequest = $state.raw<Promise<void> | undefined>();
let catalogLoaded = $state(false);
let mayCreateAccountIdentity = $state(false);
let statuses = $state.raw<Record<string, string>>({});
let syncErrors = $state.raw<Record<string, string>>({});
let error = $state<string | null>(null);
let logoutError = $state<string | null>(null);
let setupUrl = $state<string | null>(null);
let members = $state.raw<MemberScope | undefined>(undefined);
let memberError = $state<string | null>(null);
let invites = $state.raw<InviteView[]>([]);
let inviteError = $state<string | null>(null);
let invitesChecked = $state(false);
let stopMemberWakeups: (() => void) | undefined;
const cleanupError =
  "Sign-out is incomplete. Let this site keep data in the browser, then retry sign-out. Local vaults are still available.";

/** The server that the User saved or that this build supplies. */
function configuredOrigin() {
  return resolveNodeOrigin(env["PUBLIC_UNIFIED_ORIGIN"]);
}

function getSdk() {
  // A session in progress keeps its server, also after another tab removes the saved one.
  if (sdkPromise) return sdkPromise;
  const nodeOrigin = configuredOrigin();
  if (!nodeOrigin) {
    return Promise.reject(new Error("Save a Sync Server URL in Settings, then sign in."));
  }
  const {
    PUBLIC_IDP_BASE_URL: idpBaseUrl,
    PUBLIC_STORAGE_BASE_URL,
    PUBLIC_STORAGE_URL = PUBLIC_STORAGE_BASE_URL,
    PUBLIC_OIDC_CLIENT_ID: clientId,
    PUBLIC_OIDC_APPLICATION_URI: applicationUri = import.meta.env["TAURI"]
      ? "https://password-manager.localhost:1355"
      : undefined,
    PUBLIC_OIDC_REDIRECT_URI: redirectUri = new URL(resolve("/callback"), location.origin).href,
    PUBLIC_OIDC_SCOPES: scopes,
  } = env;
  sdkPromise = createBrowserApplicationSdk({
    nodeOrigin,
    ...(idpBaseUrl === undefined ? {} : { idpBaseUrl }),
    ...(PUBLIC_STORAGE_URL === undefined ? {} : { storageBaseUrl: PUBLIC_STORAGE_URL }),
    ...(clientId === undefined ? {} : { clientId }),
    ...(applicationUri === undefined ? {} : { applicationUri }),
    ...(scopes === undefined ? {} : { scopes }),
    redirectUri,
    name: "Password Manager",
    onSyncStatus(next) {
      statuses = { ...statuses, [next.databaseName]: next.status };
      const failure = syncFailure(next);
      const nextErrors = { ...syncErrors };
      // A denied exchange stays visible until the next one, so an edit is never silently lost.
      if (failure) nextErrors[next.databaseName] = failure;
      else delete nextErrors[next.databaseName];
      syncErrors = nextErrors;
      if (next.status === "synced" || next.status === "idle" || next.status === "error") {
        joinExchanges.get(next.databaseName)?.();
        if (identityResource?.name === next.databaseName) {
          void finishIdentityRestore().catch(() => {});
        }
        void vaultStateModule.refreshVaultSelector().catch(() => {});
      }
    },
  })
    .then((sdk) => {
      sdk.subscribe((session) => {
        const wasAuthenticated = authenticated;
        const previousScope = accountScope;
        sessionSubject = session.identity?.subject;
        authenticated = session.status === "authenticated";
        if (authenticated && wasAuthenticated && session.generation === generation) return;
        generation = session.generation;
        const identity = authenticated ? session.identity : undefined;
        accountScope =
          identity && JSON.stringify([identity.issuer, identity.application, identity.subject]);
        const accountChanged = previousScope !== undefined && previousScope !== accountScope;
        accountRestore = "checking";
        catalogLoaded = false;
        mayCreateAccountIdentity = false;
        catalogRequest = undefined;
        identityResource = undefined;
        invites = [];
        invitesChecked = false;
        members = undefined;
        memberError = null;
        inviteError = null;
        void vaultStateModule.setAccount(accountScope).catch(() => {});
        if (connections.size > 0) pendingReleases.push(...[...connections.values()]);
        connections.clear();
        statuses = {};
        syncErrors = {};
        if (pendingReleases.length > 0 || accountChanged) {
          sessionCleanup = (async () => {
            try {
              // One failed release must not strand the other attachments' detach.
              let failure: unknown;
              for (const stale of [...pendingReleases]) {
                try {
                  await release(stale);
                  pendingReleases = pendingReleases.filter((entry) => entry !== stale);
                } catch (cause) {
                  failure ??= cause;
                }
              }
              if (failure) throw failure;
            } finally {
              if (accountChanged) await vaultStateModule.showVaultSelector();
            }
          })();
          void sessionCleanup.catch((cause: unknown) => {
            console.error("Could not finish sign-out cleanup", cause);
          });
        }
        if (authenticated) {
          void sessionCleanup.then(() => restoreAccountVaults()).catch(() => {});
          startMemberWakeups();
          void refreshMembers();
          void refreshInvites();
        } else {
          releaseMemberWakeups();
        }
      });
      return sdk;
    })
    .catch((cause: unknown) => {
      sdkPromise = undefined;
      throw cause;
    });
  return sdkPromise;
}

let generation = 0;
const sharedBindings = new Map<string, string>();

async function ownedVaultResources(
  storage: ScopedStorage,
  identityName: string,
  scope: string,
  localNames: string[]
) {
  try {
    const resources = await storage.listDatabases();
    return {
      owned: resources.filter(({ ownerSubject, memberRole }) => !ownerSubject && !memberRole),
      canInitialize: true,
    };
  } catch (cause) {
    if (
      !(cause instanceof DatabaseOperationError) ||
      (cause.status !== 404 && cause.status !== 405)
    )
      throw cause;
    // A joined Node serves selected SQL Replicas by known creation key, not their catalog.
    const keys = new Set([identityName, PRIMARY_VAULT_DATABASE_NAME]);
    for (const name of localNames) {
      const binding = await accountVault(name);
      if (binding?.subject === scope) keys.add(binding.remoteName);
    }
    const results = await Promise.all(
      [...keys].map(async (name) => {
        const resource = await storage.findSqlDatabaseByCreationKey(name);
        return resource && { id: resource.id, name };
      })
    );
    return { owned: results.filter((resource) => resource !== undefined), canInitialize: false };
  }
}

function restoreAccountVaults() {
  const scope = accountScope;
  const current = generation;
  if (!scope || sdkPromise === undefined || catalogRequest !== undefined) return catalogRequest;
  const retry = catalogLoaded;
  accountRestore = "checking";
  mayCreateAccountIdentity = false;
  catalogRequest = (async () => {
    const sdk = await getSdk();
    const name = await userIdentityDatabaseName(scope);
    const storage = sdk.storage();
    const [names, cachedIdentity] = await Promise.all([
      localVaultDatabaseNames(),
      readUserIdentity(scope),
    ]);
    if (accountScope !== scope || generation !== current) return;
    if (cachedIdentity) accountRestore = "ready";
    const { owned, canInitialize } = await ownedVaultResources(storage, name, scope, names);
    if (accountScope !== scope || generation !== current) return;
    const localNames = new Set(names);
    // Existing account vaults must never get a replacement identity.
    const remoteIdentity = owned.find((entry) => entry.name === name);
    identityResource = remoteIdentity && { name, id: remoteIdentity.id };
    const vaults = owned.filter((resource) => resource.name && isVaultDatabaseName(resource.name));
    if (remoteIdentity || cachedIdentity) {
      for (const { id, name: remoteName } of vaults) {
        if (remoteName) await restoreAccountVault(scope, remoteName, id, localNames);
      }
    }
    catalogLoaded = true;
    mayCreateAccountIdentity =
      canInitialize && !cachedIdentity && !remoteIdentity && vaults.length === 0;
    if (cachedIdentity || mayCreateAccountIdentity) accountRestore = "ready";
    else if (!remoteIdentity) accountRestore = "error";
    await trackDatabases([...localNames]);
    await vaultStateModule.refreshVaultSelector();
    if (retry && generation === current) {
      for (const connection of connections.values()) connection.attachment?.sync();
    }
  })()
    .catch(() => {
      if (generation === current) accountRestore = "error";
    })
    .finally(() => {
      if (generation === current) catalogRequest = undefined;
    });
  return catalogRequest;
}

async function finishIdentityRestore() {
  const scope = accountScope;
  const current = generation;
  if (!scope || !identityResource || accountRestore === "ready") return;
  const exists = await readUserIdentity(scope).catch(() => undefined);
  if (generation === current && accountScope === scope) {
    accountRestore = exists ? "ready" : "error";
    await vaultStateModule.refreshVaultSelector();
  }
}

async function openAccountIdentity(password: CryptoKey, requireSession: () => void) {
  const scope = accountScope;
  const current = generation;
  if (!scope || accountRestore !== "ready")
    throw new Error(
      "Your account vaults are not restored. Select Retry account restore, then try again."
    );
  const guard = () => {
    requireSession();
    if (scope !== accountScope || current !== generation)
      throw new Error("The signed-in account changed. Try again.");
  };
  if (mayCreateAccountIdentity) {
    const storage = await memberStorage();
    const name = await userIdentityDatabaseName(scope);
    if (await storage.findSqlDatabaseByCreationKey(name)) {
      void restoreAccountVaults();
      throw new Error(
        "Your server already has a master password for this account. Wait until your account vaults are ready, then try again."
      );
    }
  }
  const identity = await openUserIdentity(scope, password, mayCreateAccountIdentity, guard);
  guard();
  mayCreateAccountIdentity = false;
  return identity;
}

async function release(previous: Connection) {
  joinExchanges.get(previous.databaseName)?.();
  try {
    await previous.attaching;
    await previous.attachment?.detach();
  } finally {
    previous.database?.close();
    previous.database = undefined;
  }
}

async function attach(sdk: ApplicationSdk, current: Connection) {
  const { databaseName } = current;
  statuses = { ...statuses, [databaseName]: "connecting" };
  let database: Database | undefined;
  try {
    if (connections.get(databaseName) !== current) return;
    const options = await openSyncDatabase(databaseName);
    database = options.database;
    if (connections.get(databaseName) !== current) {
      database.close();
      return;
    }
    current.database = database;
    const resourceId = current.resourceId;
    current.attachment = sdk.attachSqlDatabase({
      ...options,
      ...(resourceId === undefined ? {} : { resourceId }),
    });
  } catch {
    if (connections.get(databaseName) === current) {
      statuses = { ...statuses, [databaseName]: "error" };
    }
    joinExchanges.get(databaseName)?.();
    if (current.database === database) current.database = undefined;
    database?.close();
  }
}

/** Attach only vaults explicitly bound to the verified account or accepted as shares. */
async function trackDatabases(restoredNames?: string[]) {
  const scope = accountScope;
  const subject = sessionSubject;
  if (!authenticated || !sdkPromise || !scope || !subject) return;
  const currentGeneration = generation;
  const sdk = await sdkPromise;
  const names = restoredNames ?? (await localVaultDatabaseNames());
  const targets = new Map<string, string | undefined>();
  for (const name of names) {
    const binding = await accountVault(name);
    if (binding?.subject === scope) targets.set(name, binding.resourceId);
    if (!binding) {
      const shared = await readSharedVaultBinding(name);
      if (shared?.subject === scope) {
        sharedBindings.set(name, shared.resourceId);
        targets.set(name, shared.resourceId);
      }
    }
  }
  if (identityResource) targets.set(identityResource.name, identityResource.id);
  else if (await readUserIdentity(scope))
    targets.set(await userIdentityDatabaseName(scope), undefined);
  if (!authenticated || generation !== currentGeneration) return;
  const busy = new Set([
    ...connections.keys(),
    ...pendingReleases.map(({ databaseName }) => databaseName),
  ]);
  for (const [databaseName, resourceId] of targets) {
    if (busy.has(databaseName)) continue;
    const next: Connection = {
      generation,
      databaseName,
      resourceId,
    };
    connections.set(databaseName, next);
    statuses = { ...statuses, [databaseName]: "connecting" };
    next.attaching = attach(sdk, next);
  }
}

/** Refresh attachments after a vault is created or imported. */
async function refreshVaultSync() {
  try {
    if (isExtension) {
      await sendRequest({ type: "sync:wake" });
      await readWorkerSync();
    } else if (catalogLoaded) await trackDatabases();
    else await restoreAccountVaults();
  } catch (cause) {
    showAuthError(cause, "Could not start sync.");
  }
}

async function selectedRoomDatabase(bound: string | undefined) {
  const open = vaultStateModule.vaultData?.vault.databaseName;
  const vaults =
    bound || open || isExtension ? [] : (await listVaults()).filter(vaultStateModule.canOpenVault);
  const name = roomDatabase(bound, open, vaults, isExtension);
  if (!name) throw new Error("Unlock the vault you want to pair first.");
  return name;
}

/** Whether the local identity opens this vault, so its devices may share that identity. */
async function usesLocalIdentity(databaseName: string): Promise<boolean> {
  return (
    !authenticated &&
    !workerAuthenticated &&
    !(await accountVault(databaseName)) &&
    !(await readSharedVaultBinding(databaseName))
  );
}

async function openRoom(room: PeerRoom): Promise<SyncedStores> {
  const bound = roomVault(room);
  if (!bound) return {};
  const { databaseName, offerLocalIdentity } = bound;
  const options = await openSyncDatabase(databaseName);
  return {
    sql: [
      {
        ...options,
        greeting: {
          async offer() {
            if (!offerLocalIdentity || !(await usesLocalIdentity(databaseName))) return null;
            const identity = await readUserIdentity(LOCAL_IDENTITY_SUBJECT);
            return identity ? { ...identity.record } : null;
          },
          async receive(value) {
            const received = value as UserIdentityRecord | null;
            if (
              received?.subject !== LOCAL_IDENTITY_SUBJECT ||
              offerLocalIdentity ||
              !(await usesLocalIdentity(databaseName)) ||
              (await readUserIdentity(LOCAL_IDENTITY_SUBJECT))
            )
              return;
            await writeUserIdentity(received);
          },
        },
        onSync: () => void vaultStateModule.refreshVaultSelector().catch(() => {}),
      },
    ],
    close: () => options.database.close(),
  };
}

/** Syncs one vault with approved devices. Storage sync stays active next to it. */
const deviceSync: DeviceSync = app.syncDevices({
  signalingUrl: () =>
    unifiedSignalingUrl(configuredOrigin()) || env["PUBLIC_SIGNALING_URL"] || defaultSignalingUrl,
  stunServers: parseStunServers(env["PUBLIC_STUN_SERVERS"]),
  open: openRoom,
  async bind({ created, current, details }) {
    const databaseName = await selectedRoomDatabase(roomVault(current)?.databaseName);
    if (details !== databaseName) {
      throw new Error(
        "The selected vault changed. Reload Settings and check the vault before pairing."
      );
    }
    (await openVaultDatabase(databaseName)).close();
    await requirePristineVault(databaseName);
    if (isExtension) await sendRequest({ type: "sync:wake" });
    const offerLocalIdentity = created && (await usesLocalIdentity(databaseName));
    return { databaseName, ...(offerLocalIdentity ? { offerLocalIdentity } : {}) };
  },
});
deviceSync.watch((next) => {
  deviceStatus = next;
});

const MAX_SUBJECT_LENGTH = 255;
const WAKEUP_EVENTS = ["online", "focus", "pageshow"];

function memberStorage(): Promise<ScopedStorage> {
  if (!authenticated) {
    return Promise.reject(new Error("Sign in before you manage the vault members."));
  }
  return getSdk().then((sdk) => sdk.storage());
}

function readMembers(): MemberView[] {
  const unlocked = vaultStateModule.vaultData;
  if (!unlocked) return members?.entries ?? [];
  return members?.databaseName === unlocked.vault.databaseName &&
    members.vaultId === unlocked.vault.id
    ? members.entries
    : [];
}

/** The vault to manage: the unlocked one, or the one this session last listed. */
function currentScope(): MemberScope | undefined {
  const unlocked = vaultStateModule.vaultData;
  if (!unlocked) return members;
  return {
    vaultId: unlocked.vault.id,
    databaseName: unlocked.vault.databaseName,
    entries: readMembers(),
  };
}

function writeMembers(scope: MemberScope, entries: MemberView[]) {
  members = { ...scope, entries };
}

function memberFailure(cause: unknown) {
  memberError = errorMessage(
    cause,
    "Could not load the vault members. Reload the page to try again."
  );
}

function startMemberWakeups() {
  if (stopMemberWakeups) return;
  for (const event of WAKEUP_EVENTS) globalThis.addEventListener(event, wakeMembers);
  document?.addEventListener("visibilitychange", visibleMembers);
  stopMemberWakeups = () => {
    for (const event of WAKEUP_EVENTS) globalThis.removeEventListener(event, wakeMembers);
    document?.removeEventListener("visibilitychange", visibleMembers);
    stopMemberWakeups = undefined;
  };
}

function releaseMemberWakeups() {
  stopMemberWakeups?.();
  members = undefined;
  invites = [];
}

function wakeMembers() {
  if (!authenticated) return;
  void refreshMembers();
  void refreshInvites();
}

function visibleMembers() {
  if (document.visibilityState === "visible") wakeMembers();
}

/** The server's denial for one database, kept until the next exchange reports a status. */
function syncFailure(status: ApplicationSyncStatus): string | undefined {
  return status.status === "error" ? syncErrorMessage(status.error) : undefined;
}

/** Lists the grants the server addresses to this User, without any password. */
async function refreshInvites() {
  if (!authenticated || !sessionSubject) return;
  const current = generation;
  try {
    const listed = await listInvites(await memberStorage(), sessionSubject);
    if (current !== generation) return;
    invites = listed.map(toInviteView);
    inviteError = null;
  } catch (cause) {
    if (current === generation) inviteFailure(cause);
  } finally {
    if (current === generation) invitesChecked = true;
  }
}

function inviteFailure(cause: unknown) {
  inviteError = errorMessage(cause, "Could not load your invites. Reload the page to try again.");
}

/** Opens the shared vault of one grant, and restores it first when this device does not have it. */
async function openSharedVault(databaseName: string, vaultId: string, guard: () => void) {
  const find = async () =>
    (await listVaults()).find(
      (entry) => entry.databaseName === databaseName && entry.id === vaultId
    );
  let vault = await find();
  if (!vault) {
    const exchange = Promise.withResolvers<void>();
    joinExchanges.set(databaseName, exchange.resolve);
    try {
      if (connections.has(databaseName)) globalThis.dispatchEvent(new Event("online"));
      await trackDatabases();
      if (!connections.has(databaseName))
        throw new Error("Could not start sync for this vault. Reload the page, then try again.");
      await exchange.promise;
      guard();
      vault = await find();
      if (!vault)
        throw new Error(
          syncErrors[databaseName] ?? "This vault is not on your server yet. Try again later."
        );
    } finally {
      joinExchanges.delete(databaseName);
    }
  }
  guard();
  await vaultStateModule.selectVault(vault);
}

function showInviteState(resourceId: string, state: InviteView["state"]) {
  invites = invites.map((invite) =>
    invite.resourceId === resourceId ? { ...invite, state } : invite
  );
}

/**
 * Takes one invite to its next step with the identity already unlocked for this account: submits
 * the public key, or claims the grant and opens the vault. Other invites keep their state.
 */
async function acceptInvite(resourceId: string) {
  const subject = sessionSubject;
  const scope = accountScope;
  if (!authenticated || !subject || !scope) throw new Error("Sign in before you accept an invite.");
  const { publicKey, guard, openVaultId } = vaultStateModule.captureAccountIdentity(scope);
  const storage = await memberStorage();
  const listed = await listInvites(storage, subject);
  guard();
  const grant = listed.find((entry) => entry.resourceId === resourceId);
  if (!grant)
    throw new Error("This invite is no longer available. Ask the owner for a new invite.");
  invites = listed.map(toInviteView);
  if (grant.state === "pending") {
    await submitMemberPublicKey(storage, resourceId, publicKey);
    showInviteState(resourceId, "keyed");
    return;
  }
  // The owner did not supply the protected vault key yet.
  if (grant.state === "keyed") return;
  const vaultId = await openVaultId(grant.wrappedKey);
  if (!vaultId)
    throw new Error("Your account cannot open this vault. Ask the owner for a new invite.");
  const databaseName = await joinSharedVault(vaultId, resourceId, scope);
  guard();
  if (grant.state === "ready") {
    await claimMemberGrant(storage, resourceId);
    showInviteState(resourceId, "claimed");
  }
  await openSharedVault(databaseName, vaultId, guard);
}

/**
 * Lists the vault's members and wraps the vault key to every submitted public key that still
 * needs it, while this vault stays unlocked. The server stores only the protected key.
 */
let memberRefresh: Promise<void> | undefined;
function refreshMembers() {
  memberRefresh ??= readAndWrapMembers().finally(() => {
    memberRefresh = undefined;
  });
  return memberRefresh;
}

async function ownedMemberResource(storage: ScopedStorage, databaseName: string) {
  const binding = await accountVault(databaseName);
  if (!binding || binding.subject !== accountScope)
    throw new Error("Link this vault to your account first.");
  return binding.resourceId ?? memberResourceId(storage, binding.remoteName);
}

async function readAndWrapMembers() {
  if (!authenticated) return;
  const unlocked = vaultStateModule.vaultData;
  const scope = currentScope();
  if (!scope || sharedBindings.has(scope.databaseName)) return;
  const vault = unlocked?.vault;
  try {
    if (!(await accountVault(scope.databaseName))) return;
    const storage = await memberStorage();
    const resourceId = await ownedMemberResource(storage, scope.databaseName);
    const grants: MemberGrant[] = await listMemberGrants(storage, resourceId);
    writeMembers(scope, mergeMembers(scope.entries, grants.map(toMemberView), revokingSubject));
    let failure: unknown;
    if (vault) {
      const wrappedMembers = await wrapMemberKeys(
        storage,
        resourceId,
        scope.vaultId,
        grants,
        (publicKey) => vault.wrapVaultKey(publicKey)
      );
      if (wrappedMembers.wrapped.length > 0) {
        writeMembers(
          scope,
          readMembers().map((member) =>
            wrappedMembers.wrapped.includes(member.subject) ? { ...member, state: "ready" } : member
          )
        );
      }
      failure = wrappedMembers.failure;
    }
    memberError =
      failure === undefined
        ? null
        : errorMessage(failure, "Could not give a member access. Reload the page to try again.");
  } catch (cause) {
    memberFailure(cause);
  }
}

function markRevoked(entries: readonly MemberView[], memberSubject: string): MemberView[] {
  return entries.map((member) =>
    member.subject === memberSubject ? { ...member, state: "revoked" } : member
  );
}

/** Invites one User by their sharing ID, which is their User subject, not an e-mail address. */
async function inviteMember(memberSubject: string) {
  const subject = memberSubject.trim();
  const scope = currentScope();
  if (!subject) throw new Error("Enter the person's sharing ID.");
  if (subject.length > MAX_SUBJECT_LENGTH)
    throw new Error("A sharing ID has at most 255 characters. Check the ID and try again.");
  if (subject === sessionSubject)
    throw new Error("This is your own sharing ID. Enter the other person's sharing ID.");
  if (!scope) throw new Error("Unlock the vault before you invite a person.");
  const storage = await memberStorage();
  const resourceId = await ownedMemberResource(storage, scope.databaseName);
  const existing = await listMemberGrants(storage, resourceId);
  if (existing.some((member) => member.subject === subject)) {
    writeMembers(scope, mergeMembers(scope.entries, existing.map(toMemberView)));
    throw new Error(
      "This person already has an invite or access. Revoke it before you invite them again."
    );
  }
  await createMemberGrant(storage, resourceId, { memberSubject: subject, role: "read-write" });
  // A refresh that listed the grants before this change does not show the new invite.
  while (memberRefresh !== undefined) await memberRefresh;
  await refreshMembers();
}

/** A refresh during a revoke keeps this member listed, so the row does not disappear and return. */
let revokingSubject: string | undefined;
async function revokeMember(memberSubject: string) {
  const scope = currentScope();
  if (!scope) {
    memberError = "Unlock the vault before you manage its members.";
    return;
  }
  revokingSubject = memberSubject;
  try {
    const storage = await memberStorage();
    const resourceId = await ownedMemberResource(storage, scope.databaseName);
    await revokeMemberGrant(storage, resourceId, memberSubject);
    // A refresh that listed the grant before this change would write it back.
    while (memberRefresh !== undefined) await memberRefresh;
    writeMembers(scope, markRevoked(scope.entries, memberSubject));
    memberError = null;
  } catch (cause) {
    memberFailure(cause);
  } finally {
    revokingSubject = undefined;
  }
}

function showAuthError(cause: unknown, fallback: string) {
  if (cause instanceof NodeSetupRequiredError) {
    setupUrl = env["PUBLIC_NODE_SETUP_URL"] ?? null;
    error = "Finish server setup, then sign in to sync. You can still use local vaults.";
  } else {
    setupUrl = null;
    error = errorMessage(cause, fallback);
  }
}

function restore() {
  startup ??= (async () => {
    if (isExtension) {
      if (!workerListening) {
        workerListening = true;
        listenToWorker((notice) => {
          if (notice.type === "sync:changed") void readWorkerSync().catch(() => {});
        });
      }
      await refreshVaultSync();
      return;
    }
    await trackDatabases();
    const origin = configuredOrigin();
    if (!origin) return;
    error = null;
    setupUrl = null;
    const sdk = await getSdk();
    // Local vaults stay usable; report the server once, without blocking startup.
    void checkNodeHealth(origin).catch((cause: unknown) => {
      notifications.add(
        "Server unreachable",
        errorMessage(cause, "Could not reach your server. Check your connection, then try again."),
        "error"
      );
    });
    try {
      await sdk.restore();
    } catch (cause) {
      if (sdk.session.status === "ended") {
        logoutError =
          "Could not restore sign-in. Retry sign-out to confirm that saved credentials are clear.";
      }
      throw cause;
    }
  })()
    .catch((cause: unknown) => {
      startup = undefined;
      showAuthError(cause, "Could not restore sign-in.");
    })
    .finally(() => {
      startupSettled = true;
    });
  return startup;
}

/** Whether account restore can no longer add a vault to this list. */
function vaultListFinal(vaults: readonly VaultIdentity[]): boolean {
  // The extension worker does not restore an account catalog.
  if (isExtension) return true;
  if (!startupSettled) return false;
  if (!authenticated) return true;
  if (accountRestore !== "ready" || !catalogLoaded || catalogRequest) return false;
  const listed = new Set(vaults.map(({ databaseName }) => databaseName));
  return Object.entries(statuses).every(
    ([databaseName, status]) =>
      !isVaultDatabaseName(databaseName) ||
      listed.has(databaseName) ||
      status === "synced" ||
      status === "idle"
  );
}

/**
 * The channels that sync the open vault, or any vault of this profile. Undefined until the saved
 * device binding and the sign-in are known.
 */
function syncChannels(scope: "vault" | "profile"): SyncChannels | undefined {
  const open = scope === "vault" ? vaultStateModule.vaultData : null;
  if (!deviceStatus?.room && deviceStatus?.state !== "off") return undefined;
  const roomName = roomVault(deviceStatus.room)?.databaseName;
  const devices = open ? roomName === open.vault.databaseName : roomName !== undefined;
  // The extension syncs each of its vaults after sign-in, without an account link.
  if (isExtension)
    return workerAuthenticated === undefined ? undefined : { devices, server: workerAuthenticated };
  if (open) return { devices, server: open.subject !== LOCAL_IDENTITY_SUBJECT };
  return authenticated || startupSettled ? { devices, server: authenticated } : undefined;
}

export const application = {
  get isAuthenticated() {
    return authenticated;
  },
  get isSignedIn() {
    return isExtension ? workerAuthenticated === true : authenticated;
  },
  get syncStatuses() {
    return statuses;
  },
  get syncErrors(): Readonly<Record<string, string>> {
    return syncErrors;
  },
  /** The server's denial for the unlocked vault, which the editor shows instead of losing it. */
  get syncError(): string | null {
    const databaseName = vaultStateModule.vaultData?.vault.databaseName;
    if (!databaseName) return null;
    return syncErrors[databaseName] ?? null;
  },
  get syncStatus(): Status {
    return aggregate(statuses);
  },
  get error() {
    return error;
  },
  get logoutError() {
    return logoutError;
  },
  get setupUrl() {
    return setupUrl;
  },
  deviceSync,
  get deviceStatus() {
    return deviceChannelStatus(deviceStatus);
  },
  /** Devices approved for the Room. This does not say that they have the latest changes. */
  get approvedDevices() {
    return deviceStatus?.devices.length ?? 0;
  },
  /** The vault database that this profile syncs with approved devices. */
  get roomDatabase() {
    return roomVault(deviceStatus?.room)?.databaseName;
  },
  syncChannels,
  get accountRestore() {
    return accountRestore;
  },
  vaultListFinal,
  restoreAccountVaults,
  async createAccountVault(name: string) {
    await vaultStateModule.createAccountVault(name, openAccountIdentity);
    await refreshVaultSync();
  },
  async linkLocalVault() {
    await vaultStateModule.linkLocalVault(async (password, guard, vault) => {
      const account = await openAccountIdentity(password, guard);
      const storage = await memberStorage();
      // A different device can already have linked a local primary vault for this account.
      const existing = await storage.findSqlDatabaseByCreationKey(vault.databaseName);
      guard();
      if (!existing) return { account, remoteName: vault.databaseName };
      const remoteName = vaultDatabaseName(vault.id);
      if (remoteName === vault.databaseName) {
        return { account, remoteName, resourceId: existing.id };
      }
      const { id } = await storage.ensureDatabase({ creationKey: remoteName, name: remoteName });
      guard();
      return { account, remoteName, resourceId: id };
    });
    await refreshVaultSync();
  },
  async changeMasterPassword(current: string, next: string) {
    await vaultStateModule.changeMasterPassword(current, next);
    await refreshVaultSync();
  },
  get subject() {
    return sessionSubject;
  },
  get members(): MemberView[] {
    return readMembers();
  },
  get memberError() {
    return memberError;
  },
  get invites(): readonly InviteView[] {
    return invites;
  },
  /** Whether an invite waits, or undefined before the first check of this sign-in. */
  get inviteWaiting(): boolean | undefined {
    if (!authenticated) return false;
    return invitesChecked ? invites.some(({ state }) => state !== "claimed") : undefined;
  },
  get inviteError() {
    return inviteError;
  },
  get nodeOrigin() {
    return configuredOrigin();
  },
  get nodeOriginOverridden() {
    return loadNodeOrigin() !== undefined;
  },
  setNodeOrigin(value: string) {
    if (authenticated || workerAuthenticated)
      throw new Error("Sign out before you change the Sync Server URL.");
    saveNodeOrigin(value);
    sdkPromise = undefined;
    startup = undefined;
    error = null;
    setupUrl = null;
    deviceSync.refresh();
  },
  resetNodeOrigin() {
    if (authenticated || workerAuthenticated)
      throw new Error("Sign out before you change the Sync Server URL.");
    clearNodeOrigin();
    sdkPromise = undefined;
    startup = undefined;
    error = null;
    setupUrl = null;
    deviceSync.refresh();
  },
  inviteMember,
  revokeMember,
  refreshMembers,
  refreshVaultSync,
  acceptInvite,
  refreshInvites,
  restore,
  async signin() {
    await restore();
    if (isExtension) {
      const node = configuredOrigin();
      if (!node) return;
      error = null;
      try {
        await sendRequest({ type: "sync:signin", node });
      } catch (cause) {
        showAuthError(cause, "Could not start sign-in.");
      }
      return;
    }
    if (logoutError || authenticated || !sdkPromise) return;
    error = null;
    setupUrl = null;
    try {
      await (await getSdk()).signin();
    } catch (cause) {
      showAuthError(cause, "Could not start sign-in.");
    }
  },
  async handleSigninCallback(url: URL) {
    if (isExtension) throw new Error("Use the extension sign-in callback.");
    try {
      await (await getSdk()).handleSigninCallback(url);
      startup = Promise.resolve();
    } finally {
      startupSettled = true;
    }
  },
  async signout() {
    if (isExtension) {
      try {
        await sendRequest({ type: "sync:signout" });
        await vaultStateModule.showVaultSelector();
        await readWorkerSync();
        logoutError = null;
        error = null;
      } catch {
        logoutError = cleanupError;
      }
      return;
    }
    let failed = false;
    const retry = [...pendingReleases];
    try {
      await vaultStateModule.showVaultSelector();
    } catch {
      failed = true;
    }
    try {
      await (await getSdk()).signout();
    } catch {
      failed = true;
    }
    try {
      await sessionCleanup.catch(() => {
        failed = true;
      });
      for (const stale of retry) {
        if (!pendingReleases.includes(stale)) continue;
        await release(stale);
        pendingReleases = pendingReleases.filter((entry) => entry !== stale);
      }
    } catch {
      failed = true;
    }
    sessionCleanup = Promise.resolve();
    if (failed) {
      logoutError = cleanupError;
    } else {
      logoutError = null;
      error = null;
    }
  },
};

function aggregate(values: Record<string, string>): Status {
  const statuses = Object.values(values);
  return statuses.includes("error")
    ? "error"
    : statuses.includes("connecting")
      ? "connecting"
      : statuses.includes("syncing")
        ? "syncing"
        : statuses.includes("synced")
          ? "synced"
          : "idle";
}
