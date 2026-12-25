import {
  type ApplicationSdk,
  type ApplicationSyncStatus,
  checkNodeHealth,
  createBrowserApplicationSdk,
  createRoomPhrase,
  type DirectSyncScope,
  type DirectSyncSession,
  deriveRoomId,
  getBrowserPeerStore,
  NodeSetupRequiredError,
  type PeerConnection,
  type ResourceMemberRole,
  type ScopedStorage,
  startDirectSyncSession,
} from "@ofsdk/sdk";
import { resolve } from "$app/paths";
import { env } from "$env/dynamic/public";
import {
  claimedInvites,
  claimMemberGrant,
  type InviteView,
  invitesNeedingKey,
  keyedInvites,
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
import {
  claimVaultSyncMode,
  readVaultSyncMode,
  releaseVaultSyncMode,
  type VaultSyncMode,
} from "$lib/devices/vault-binding";
import { listenToWorker, sendRequest } from "$lib/extension/client";
import { isExtension } from "$lib/shared/runtime";
import { notifications } from "$lib/shared/state/notifications.svelte";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import {
  openUserIdentity,
  readUserIdentity,
  type UserIdentityRecord,
  writeUserIdentity,
} from "$lib/user-identity";
import {
  LOCAL_IDENTITY_SUBJECT,
  readSharedVaultBinding,
} from "$lib/vault/storage/local-shared-vaults";
import { openWrappedVaultKey } from "$lib/vault/storage/protected-vault-key";
import { openVaultDatabase } from "$lib/vault/storage/shared-database";
import {
  PRIMARY_VAULT_DATABASE_NAME,
  validateVaultDatabase,
  vaultHistoryRecords,
} from "$lib/vault/storage/vault-format";
import { joinSharedVault, listVaults, type VaultIdentity } from "$lib/vault/vault";
import { openSyncDatabase, syncDatabaseNames } from "./sync-databases";

type Attachment = ReturnType<ApplicationSdk["attachSqlDatabase"]>;
type Database = Awaited<ReturnType<typeof openVaultDatabase>>;
type PeerStore = Awaited<ReturnType<typeof getBrowserPeerStore>>;
type Status = "idle" | "connecting" | "syncing" | "synced" | "error" | "signaling";
type Connection = {
  generation: number;
  databaseName: string;
  /** The shared Resource this database synchronizes with, instead of its creation key. */
  resourceId?: string;
  database?: Database;
  attachment?: Attachment;
  attaching?: Promise<void>;
};
type Direct = {
  session: DirectSyncSession;
  store: PeerStore;
  scope: DirectSyncScope;
  url: string;
};
/** The vault these member views belong to. The unlock state is not part of the scope. */
type MemberScope = {
  vaultId: string;
  databaseName: string;
  entries: MemberView[];
};

let direct = $state.raw<Direct | undefined>(undefined);
let deviceStartup: Promise<PeerStore> | undefined;
let mode = $state.raw<VaultSyncMode | undefined>(undefined);
let directStatus = $state<Status>("idle");
let owner: "idle" | "syncing" | "synced" | "error" = "idle";
let sdkPromise: Promise<ApplicationSdk> | undefined;
let startup: Promise<void> | undefined;
const connections = new Map<string, Connection>();
const joinExchanges = new Map<string, () => void>();
let pendingReleases: Connection[] = [];
let sessionCleanup: Promise<void> = Promise.resolve();
let authenticated = $state(false);
let workerAuthenticated = $state(false);
let workerListening = false;

async function readWorkerSync() {
  const status = await sendRequest({ type: "sync:status" });
  workerAuthenticated = status.signedIn;
  statuses = status.statuses;
  syncErrors = status.errors;
}
let sessionSubject = $state<string | undefined>(undefined);
let statuses = $state.raw<Record<string, string>>({});
let syncErrors = $state.raw<Record<string, string>>({});
let error = $state<string | null>(null);
let logoutError = $state<string | null>(null);
let setupUrl = $state<string | null>(null);
let members = $state.raw<MemberScope | undefined>(undefined);
let memberError = $state<string | null>(null);
let invites = $state.raw<InviteView[]>([]);
let inviteError = $state<string | null>(null);
let stopMemberWakeups: (() => void) | undefined;
const cleanupError =
  "Sign-out is incomplete. Check browser storage and retry sign-out. Local vaults are still available.";

function getSdk() {
  const {
    PUBLIC_UNIFIED_ORIGIN,
    PUBLIC_IDP_BASE_URL: idpBaseUrl,
    PUBLIC_STORAGE_BASE_URL,
    PUBLIC_STORAGE_URL = PUBLIC_STORAGE_BASE_URL,
    PUBLIC_OIDC_CLIENT_ID: clientId,
    PUBLIC_OIDC_APPLICATION_URI: applicationUri,
    PUBLIC_OIDC_REDIRECT_URI: redirectUri = new URL(resolve("/callback"), location.origin).href,
    PUBLIC_OIDC_SCOPES: scopes,
  } = env;
  sdkPromise ??= createBrowserApplicationSdk({
    nodeOrigin: resolveNodeOrigin(PUBLIC_UNIFIED_ORIGIN),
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
      }
    },
  })
    .then((sdk) => {
      sdk.subscribe((session) => {
        const wasAuthenticated = authenticated;
        sessionSubject = session.identity?.subject;
        authenticated = session.status === "authenticated";
        if (authenticated && wasAuthenticated && session.generation === generation) return;
        generation = session.generation;
        if (connections.size > 0) pendingReleases.push(...[...connections.values()]);
        connections.clear();
        statuses = {};
        syncErrors = {};
        if (pendingReleases.length > 0 || (wasAuthenticated && !authenticated)) {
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
              await vaultStateModule.showVaultSelector();
            }
          })();
          void sessionCleanup.catch((cause: unknown) => {
            console.error("Could not finish sign-out cleanup", cause);
          });
        }
        if (authenticated) {
          void refreshVaultSync();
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

/** The shared vaults this device joined, so a shared database attaches by Resource ID. */
async function readSharedResourceIds(names: readonly string[]): Promise<Map<string, string>> {
  const bindings = new Map<string, string>();
  for (const databaseName of names) {
    const binding = await readSharedVaultBinding(databaseName);
    if (binding) bindings.set(databaseName, binding.resourceId);
  }
  for (const [databaseName, resourceId] of bindings) sharedBindings.set(databaseName, resourceId);
  return bindings;
}

/** Names the databases that synchronization carries, without opening any of them. */
async function refreshSyncDatabases(): Promise<string[]> {
  const names = await syncDatabaseNames();
  await readSharedResourceIds(names);
  return names;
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

/**
 * Attaches every local database that appeared after sign-in, so the wallet matches the vaults.
 * A database already attached or still detaching gets no second attachment.
 */
async function trackDatabases() {
  if (!authenticated || !sdkPromise) return;
  const currentGeneration = generation;
  const sdk = await sdkPromise;
  const names = await refreshSyncDatabases();
  if (!authenticated || generation !== currentGeneration) return;
  const busy = new Set([
    ...connections.keys(),
    ...pendingReleases.map(({ databaseName }) => databaseName),
  ]);
  for (const databaseName of names) {
    if (busy.has(databaseName)) continue;
    const resourceId = sharedBindings.get(databaseName);
    if (resourceId && databaseName === mode?.databaseName) continue;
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
    } else await trackDatabases();
  } catch (cause) {
    showAuthError(cause, "Could not start sync.");
  }
}

/** One peer store per origin, shared by this coordinator and the Settings UI. */
function deviceRuntime() {
  deviceStartup ??= getBrowserPeerStore()
    .then((store) => {
      store.watchSettings(() => void syncDirectSettings());
      return store;
    })
    .catch((cause: unknown) => {
      deviceStartup = undefined;
      throw cause;
    });
  return deviceStartup;
}

async function loadSyncMode() {
  mode = await readVaultSyncMode();
  if (mode?.kind === "direct") await deviceRuntime();
  await syncDirectSettings();
  return mode;
}

/** Runs the SDK session only for the Room this vault database is bound to. */
async function syncDirectSettings() {
  const bound = mode?.kind === "direct" ? mode : undefined;
  if (!bound) {
    stopDirect();
    return;
  }
  const store = await deviceRuntime();
  const { roomId, signalingUrl } = store.settings;
  if (roomId !== bound.roomId || !signalingUrl) {
    stopDirect();
    return;
  }
  if (direct?.session && direct.scope.store === roomId && direct.url === signalingUrl) return;
  stopDirect();
  const scope: DirectSyncScope = {
    protocol: "of/password-manager/vault",
    kind: "sql",
    store: roomId,
    version: 2,
  };
  const session = startDirectSyncSession({
    signalingUrl,
    roomId,
    identity: store.identity,
    approvals: store.approvals,
    scope,
    onTransport: (transport, peer) => syncDirectVault(transport, peer, scope, bound),
    onStatus: () => publishDirectStatus(),
  });
  direct = { session, store, scope, url: signalingUrl };
  publishDirectStatus();
}

function stopDirect() {
  direct?.session.stop();
  direct = undefined;
  owner = "idle";
  publishDirectStatus();
}

/** Reports the last exchange outcome; the session keeps one attempt per approved Peer. */
function publishDirectStatus() {
  const current = direct;
  directStatus = !current
    ? "idle"
    : current.session.status.signaling === "unreachable"
      ? "signaling"
      : current.session.status.state === "joining"
        ? "connecting"
        : owner;
}

/** Hands one admitted transport to the validated SQL replica workflow. */
async function syncDirectVault(
  transport: PeerConnection,
  peer: string,
  scope: DirectSyncScope,
  bound: VaultSyncMode
) {
  const { databaseName } = bound;
  owner = "syncing";
  publishDirectStatus();
  let database: Database | undefined;
  try {
    const localOnly =
      !authenticated && !workerAuthenticated && !(await readSharedVaultBinding(databaseName));
    const identity = localOnly ? await readUserIdentity(LOCAL_IDENTITY_SUBJECT) : undefined;
    const offer = localOnly && bound.offerLocalIdentity ? identity?.record : undefined;
    await transport.send(new TextEncoder().encode(JSON.stringify(offer ?? null)));
    const frame = await transport.receive();
    transport.closed.throwIfAborted();
    if (frame.byteLength > 4096) throw new Error("Invalid Room identity frame.");
    const received = JSON.parse(
      new TextDecoder("utf-8", { fatal: true }).decode(frame)
    ) as UserIdentityRecord | null;
    if (
      localOnly &&
      !bound.offerLocalIdentity &&
      !identity &&
      !authenticated &&
      !workerAuthenticated &&
      received?.subject === LOCAL_IDENTITY_SUBJECT
    ) {
      await writeUserIdentity(received);
    }
    database = await openVaultDatabase(databaseName);
    transport.closed.throwIfAborted();
    const { protocol, version, store } = scope;
    await database.syncDirectReplica(transport, {
      scope: `${protocol}/v${version}/${store}`,
      peerKey: peer,
      records: vaultHistoryRecords,
      validate: validateVaultDatabase,
    });
    owner = "synced";
  } catch {
    owner = "error";
  } finally {
    transport.close();
    database?.close();
  }
  publishDirectStatus();
}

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
  return members?.vaultId === unlocked.vault.id ? members.entries : [];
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
  memberError = cause instanceof Error ? cause.message : "Could not reach the vault members.";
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
  return status.status === "error" ? status.error.message : undefined;
}

/** Lists the grants the server addresses to this User, without any password. */
async function refreshInvites() {
  if (!authenticated || !sessionSubject) return;
  try {
    invites = (await listInvites(await memberStorage(), sessionSubject)).map(toInviteView);
    inviteError = null;
  } catch (cause) {
    inviteFailure(cause);
  }
}

function inviteFailure(cause: unknown) {
  inviteError = cause instanceof Error ? cause.message : "Could not reach the shared vaults.";
}

/**
 * Accepts every invite this User holds: it ensures an identity, submits the public key into a
 * pending grant, and opens every grant that carries the wrapped vault key. One User's password
 * opens every vault the server shares with them, and no other User's password is used.
 */
async function acceptInvites(password: string) {
  const subject = sessionSubject;
  if (!authenticated || !subject) {
    inviteError = "Sign in before you accept a shared vault.";
    return;
  }
  try {
    const storage = await memberStorage();
    const identity = await openUserIdentity(subject, password);
    const grants = await listInvites(storage, subject);
    invites = grants.map(toInviteView);
    for (const grant of invitesNeedingKey(grants)) {
      await submitMemberPublicKey(storage, grant.resourceId, identity.record.publicKey);
    }
    inviteError = null;
    const listed = await listInvites(storage, subject);
    const localVaults = await listVaults();
    const claimed = new Set<string>();
    let joined: VaultIdentity | undefined;
    for (const grant of keyedInvites(listed)) {
      const wrapped = await openWrappedVaultKey(identity.privateKey, grant.wrappedKey);
      // A wrapped key another identity owns fails closed, and this User skips that grant.
      if (!wrapped) continue;
      wrapped.vaultKey.fill(0);
      // A grant re-invited after a revocation reopens the vault this device already holds.
      let vault = localVaults.find((entry) => entry.id === wrapped.id && entry.subject === subject);
      const databaseName = await joinSharedVault(wrapped.id, grant.resourceId, subject);
      if (grant.state === "ready") {
        await claimMemberGrant(storage, grant.resourceId);
        claimed.add(grant.resourceId);
      }
      if (!vault) {
        const exchange = Promise.withResolvers<void>();
        joinExchanges.set(databaseName, exchange.resolve);
        try {
          if (connections.has(databaseName)) globalThis.dispatchEvent(new Event("online"));
          await trackDatabases();
          if (!connections.has(databaseName)) throw new Error("Could not attach the shared vault.");
          await exchange.promise;
          if (sessionSubject !== subject) return;
          vault = (await listVaults()).find(
            (entry) => entry.databaseName === databaseName && entry.id === wrapped.id
          );
          if (!vault)
            throw new Error(
              syncErrors[databaseName] ?? "The shared vault is not on the server yet."
            );
        } finally {
          joinExchanges.delete(databaseName);
        }
      }
      joined ??= vault;
    }
    invites = claimedInvites(listed, claimed).map(toInviteView);
    if (joined) {
      await trackDatabases();
      await connections.get(joined.databaseName)?.attaching;
      await vaultStateModule.unlockExistingVault(password, joined);
    }
  } catch (cause) {
    inviteFailure(cause);
  }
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

async function readAndWrapMembers() {
  if (!authenticated) return;
  const unlocked = vaultStateModule.vaultData;
  const scope = currentScope();
  if (!scope || sharedBindings.has(scope.databaseName)) return;
  const vault = unlocked?.vault;
  try {
    const storage = await memberStorage();
    const resourceId = await memberResourceId(storage, scope.databaseName);
    const grants: MemberGrant[] = await listMemberGrants(storage, resourceId);
    writeMembers(scope, mergeMembers(scope.entries, grants.map(toMemberView)));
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
        : failure instanceof Error
          ? failure.message
          : "Could not wrap a member key.";
  } catch (cause) {
    memberFailure(cause);
  }
}

function markRevoked(entries: readonly MemberView[], memberSubject: string): MemberView[] {
  return entries.map((member) =>
    member.subject === memberSubject ? { ...member, state: "revoked" } : member
  );
}

/** One member of the vault, invited by its User subject, not by an e-mail address. */
async function inviteMember(memberSubject: string, role: ResourceMemberRole) {
  const subject = memberSubject.trim();
  const scope = currentScope();
  if (!subject) {
    memberError = "Enter the member's User subject.";
    return;
  }
  if (subject.length > MAX_SUBJECT_LENGTH) {
    memberError = "The member's User subject is at most 255 characters.";
    return;
  }
  if (subject === sessionSubject) {
    memberError = "You already own this vault. Invite another User.";
    return;
  }
  if (!scope) {
    memberError = "Unlock the vault before you manage its members.";
    return;
  }
  const granted = scope.entries.find((member) => member.subject === subject);
  if (granted && granted.state !== "revoked") {
    memberError = "That User already has a grant. Revoke it before you invite again.";
    return;
  }
  try {
    const storage = await memberStorage();
    const resourceId = await memberResourceId(storage, scope.databaseName);
    await createMemberGrant(storage, resourceId, { memberSubject: subject, role });
    const grants = await listMemberGrants(storage, resourceId);
    writeMembers(scope, mergeMembers(scope.entries, grants.map(toMemberView)));
    memberError = null;
  } catch (cause) {
    memberFailure(cause);
  }
}

async function revokeMember(memberSubject: string) {
  const scope = currentScope();
  if (!scope) {
    memberError = "Unlock the vault before you manage its members.";
    return;
  }
  try {
    const storage = await memberStorage();
    const resourceId = await memberResourceId(storage, scope.databaseName);
    await revokeMemberGrant(storage, resourceId, memberSubject);
    writeMembers(scope, markRevoked(scope.entries, memberSubject));
    memberError = null;
  } catch (cause) {
    memberFailure(cause);
  }
}

function showAuthError(cause: unknown, fallback: string) {
  if (cause instanceof NodeSetupRequiredError) {
    const { PUBLIC_NODE_SETUP_URL = "https://management.localhost:1355/setup" } = env;
    setupUrl = PUBLIC_NODE_SETUP_URL;
    error = "Finish Node setup before signing in to sync. You can still use local vaults.";
  } else {
    setupUrl = null;
    error = cause instanceof Error ? cause.message : fallback;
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
      await loadSyncMode();
      return;
    }
    await loadSyncMode();
    await trackDatabases();
    const sdk = await getSdk();
    try {
      await checkNodeHealth(resolveNodeOrigin(env["PUBLIC_UNIFIED_ORIGIN"]));
    } catch (cause) {
      // Local vaults stay usable; report the Node once, without blocking startup.
      notifications.add(
        cause instanceof Error
          ? cause.message
          : "Could not reach the Node this browser signs in to.",
        "error"
      );
    }
    try {
      await sdk.restore();
    } catch (cause) {
      if (sdk.session.status === "ended") {
        logoutError =
          "Could not restore sign-in. Retry sign-out to confirm that saved credentials are clear.";
      }
      throw cause;
    }
  })().catch((cause: unknown) => {
    startup = undefined;
    showAuthError(cause, "Could not restore sign-in.");
  });
  return startup;
}

export const application = {
  get isAuthenticated() {
    return authenticated;
  },
  get isSignedIn() {
    return isExtension ? workerAuthenticated : authenticated;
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
  get syncMode() {
    return mode;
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
  get inviteError() {
    return inviteError;
  },
  get directStatus() {
    return directStatus;
  },
  get directSession() {
    return direct?.session;
  },
  get nodeOrigin() {
    return resolveNodeOrigin(env["PUBLIC_UNIFIED_ORIGIN"]);
  },
  get nodeOriginOverridden() {
    return loadNodeOrigin() !== undefined;
  },
  setNodeOrigin(value: string) {
    if (authenticated || workerAuthenticated)
      throw new Error("Sign out before changing the Node URL.");
    saveNodeOrigin(value);
    sdkPromise = undefined;
    startup = undefined;
    error = null;
    setupUrl = null;
  },
  resetNodeOrigin() {
    if (authenticated || workerAuthenticated)
      throw new Error("Sign out before changing the Node URL.");
    clearNodeOrigin();
    sdkPromise = undefined;
    startup = undefined;
    error = null;
    setupUrl = null;
  },
  allowDirect,
  startNewChain,
  resetSyncChain,
  inviteMember,
  revokeMember,
  refreshMembers,
  refreshVaultSync,
  acceptInvites,
  restore,
  async signin() {
    await restore();
    if (isExtension) {
      error = null;
      try {
        await sendRequest({
          type: "sync:signin",
          node: resolveNodeOrigin(env["PUBLIC_UNIFIED_ORIGIN"]),
        });
      } catch (cause) {
        showAuthError(cause, "Could not start sign-in.");
      }
      return;
    }
    if (logoutError || authenticated || !sdkPromise) return;
    error = null;
    setupUrl = null;
    try {
      await loadSyncMode();
      await (await getSdk()).signin();
    } catch (cause) {
      showAuthError(cause, "Could not start sign-in.");
    }
  },
  async handleSigninCallback(url: URL) {
    if (isExtension) throw new Error("Use the extension sign-in callback.");
    await loadSyncMode();
    await (await getSdk()).handleSigninCallback(url);
    startup = Promise.resolve();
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

/** Member vaults do not yet support concurrent direct and Storage exchange. */
async function detachStorage(databaseName: string) {
  const stale = connections.get(databaseName);
  if (!stale) return;
  connections.delete(databaseName);
  const next = { ...statuses };
  delete next[databaseName];
  statuses = next;
  pendingReleases.push(stale);
  await release(stale);
  pendingReleases = pendingReleases.filter((entry) => entry !== stale);
}

async function startNewChain(): Promise<string> {
  const databaseName = mode?.databaseName ?? selectedRoomDatabase();
  const store = await deviceRuntime();
  await releaseVaultSyncMode();
  const phrase = createRoomPhrase();
  const roomId = await deriveRoomId(phrase);
  await store.saveSettings({ ...store.settings, roomId });
  await bindRoom(roomId, databaseName, true);
  return phrase;
}

function selectedRoomDatabase() {
  return vaultStateModule.vaultData?.vault.databaseName ?? PRIMARY_VAULT_DATABASE_NAME;
}

/** Drops the Room binding and the stored Room, so this browser can create or join one again. */
async function resetSyncChain(): Promise<void> {
  await releaseVaultSyncMode();
  const store = await deviceRuntime();
  await store.saveSettings({ ...store.settings, roomId: "" });
  await loadSyncMode();
  if (isExtension) await refreshVaultSync();
}

async function allowDirect(roomId: string, createdHere?: true) {
  await bindRoom(roomId, mode?.databaseName ?? selectedRoomDatabase(), createdHere);
}

async function bindRoom(roomId: string, databaseName: string, createdHere?: true) {
  const shared = await readSharedVaultBinding(databaseName);
  const offerLocalIdentity = createdHere && !authenticated && !workerAuthenticated && !shared;
  await deviceRuntime();
  const database = await openVaultDatabase(databaseName);
  database.close();
  mode = await claimVaultSyncMode({
    kind: "direct",
    roomId,
    databaseName,
    ...(offerLocalIdentity ? { offerLocalIdentity: true } : {}),
  });
  if (isExtension) await sendRequest({ type: "sync:wake" });
  else if (shared) await detachStorage(databaseName);
  await syncDirectSettings();
}

/**
 * Requests a sync now instead of waiting for a wakeup or a presence hint. A joined session
 * already keeps one attempt per approved Peer, so only a session without a Room restarts.
 */
