import {
  activateSqlSync,
  createSqlFirstUpload,
  createSqlMerge,
  createSqlRestore,
  hasPendingSqlMerge,
  readSqlSyncBinding,
  type SqlMergeApproval,
  type SqlResourceSync,
  type SqlResourceSyncStatus,
  type SqlRestoreApproval,
  sqlSyncNamespace,
} from "@ofsdk/sync-sdk/browser";
import { authState } from "$lib/auth/auth.svelte";
import { vaultHistoryRecords } from "$lib/vault/history-records";
import { openSharedDatabase, SHARED_DB_NAME } from "$lib/vault/storage/shared-database";
import { validateVaultDatabase } from "$lib/vault/storage/validate-vault-database";
import { StorageClient } from "../../../../../../packages/storage-client/src/index";

type Session = NonNullable<typeof authState.session>;

type Exchange = { controller: AbortController };
let active: Exchange | undefined;
const bindingLock = `${SHARED_DB_NAME}:storage-binding`;
const bindingTimeout = 2_000;
type Database = Awaited<ReturnType<typeof openSharedDatabase>>;
let attachment = $state.raw<{
  session: Session;
  sync: SqlResourceSync;
  database: Database;
}>();
let syncStatus = $state.raw<SqlResourceSyncStatus>();
let closingAttachment: Promise<void> | undefined;

function getSyncStatus(session: Session | null) {
  return attachment?.session === session ? syncStatus : undefined;
}

function storageAccess(session = authState.session, checkActive?: () => boolean) {
  if (!session || session !== authState.session) throw new Error("Sign in to sync first");
  const requireActive = () => {
    if (session !== authState.session || (checkActive && !checkActive()))
      throw new Error("Sign-in session ended");
  };
  const getToken = async (signal?: AbortSignal) => {
    requireActive();
    const token = await authState.getAccessToken(session, signal);
    requireActive();
    return token;
  };
  return new StorageClient({
    idpBaseUrl: session.idp,
    storageBaseUrl: session.storage,
    clientId: session.clientId,
    bearerToken: getToken,
    fetch: (input, init) => {
      requireActive();
      return fetch(input, { ...init, credentials: "omit", redirect: "error" });
    },
  });
}

const creationKey = "password-manager-local-v1";
const resourceName = "Password Manager local database";

function syncDestination(session: Session) {
  return {
    issuer: session.issuer,
    storage: session.storage,
    application: session.applicationUri,
    subject: session.user.sub,
  };
}

function namespace(session: Session) {
  return sqlSyncNamespace(syncDestination(session));
}

let reviewedUpload:
  | { session: Session; upload: ReturnType<typeof createSqlFirstUpload> }
  | undefined;

function firstUpload(session: Session) {
  if (reviewedUpload?.session === session) return reviewedUpload.upload;
  const checkActive = () => authState.hasVerifiedToken(session);
  const client = storageAccess(session, checkActive);
  const upload = createSqlFirstUpload(
    {
      ...syncDestination(session),
      clientId: session.clientId,
      loginState: session.loginState,
      checkActive,
    },
    client,
    {
      creationKey,
      name: resourceName,
      databaseName: SHARED_DB_NAME,
      async checkLocal() {
        if (hasPendingSqlMerge(SHARED_DB_NAME)) throw new Error("Resolve the pending merge first.");
      },
    }
  );
  reviewedUpload = { session, upload };
  return upload;
}

async function getBinding(expected: Session) {
  const owner = namespace(expected);
  const database = await openSharedDatabase();
  try {
    const record = await readSqlSyncBinding(database);
    if (!record) {
      const merge = currentMerge(expected).pending();
      if (merge) return merge;
      return firstUpload(expected).hasPendingSave()
        ? ({ status: "pending-save" } as const)
        : ({ status: "unbound" } as const);
    }
    if (record.namespace !== owner) return { status: "different-account" } as const;
    return { status: "bound" } as const;
  } finally {
    database.close();
  }
}

function freshRestore(expected: Session) {
  const checkActive = () => authState.hasVerifiedToken(expected);
  const client = storageAccess(expected, checkActive);
  return createSqlRestore(
    {
      ...syncDestination(expected),
      clientId: expected.clientId,
      loginState: expected.loginState,
      checkActive,
    },
    client,
    {
      creationKey,
      databaseName: SHARED_DB_NAME,
      async checkLocal() {
        if (hasPendingSqlMerge(SHARED_DB_NAME) || firstUpload(expected).hasPendingSave())
          throw new Error("Resolve the pending operation first.");
      },
      validate: validateVaultDatabase,
    }
  );
}

type RestoreInspection =
  | { mode: "restore"; approval: SqlRestoreApproval }
  | { mode: "merge"; approval: SqlMergeApproval };

function currentMerge(expected: Session) {
  const checkActive = () => authState.hasVerifiedToken(expected);
  const client = storageAccess(expected, checkActive);
  return createSqlMerge(
    {
      ...syncDestination(expected),
      clientId: expected.clientId,
      loginState: expected.loginState,
      checkActive,
    },
    client,
    {
      creationKey,
      databaseName: SHARED_DB_NAME,
      records: vaultHistoryRecords,
      validate: validateVaultDatabase,
      async checkLocal() {
        if (firstUpload(expected).hasPendingSave())
          throw new Error("Resolve the pending upload first.");
      },
    }
  );
}

async function inspectRestore(expected: Session): Promise<RestoreInspection | undefined> {
  return withExchange(expected, async (database, signal) => {
    if (await readSqlSyncBinding(database))
      throw new Error("This database already has a Storage destination.");
    if (hasPendingSqlMerge(SHARED_DB_NAME)) throw new Error("A merge is already pending.");
    if (await database.initialRestoreIsEligible()) {
      const approval = await freshRestore(expected).review(signal);
      return approval && { mode: "restore", approval };
    }
    const approval = await currentMerge(expected).review(database, signal);
    return approval && { mode: "merge", approval };
  });
}

function mergeDatabases(expected: Session, approval?: SqlMergeApproval) {
  return withExchange(expected, (database, signal) =>
    approval ? approval.approve(database, signal) : currentMerge(expected).retry(database, signal)
  );
}

function resolvePendingMerge(expected: Session) {
  return withExchange(expected, (database, signal) =>
    currentMerge(expected).resolve(database, signal)
  );
}

function clearLocal(key: string) {
  try {
    localStorage.removeItem(key);
  } catch {
    try {
      localStorage.setItem(key, "");
    } catch {
      return false;
    }
  }
  return true;
}

function clearPendingConfirmation(expected: Session) {
  if (reviewedUpload?.session !== expected) return;
  reviewedUpload.upload.clearReceipt();
  reviewedUpload = undefined;
}

function retryBindingSave(expected: Session) {
  return withExchange(expected, (database, signal) =>
    firstUpload(expected).retrySave(
      database,
      AbortSignal.any([signal, AbortSignal.timeout(bindingTimeout)])
    )
  );
}

async function withExchange<T>(
  expected: Session,
  run: (database: Database, signal: AbortSignal) => Promise<T>
) {
  if (authState.session !== expected) throw new Error("Sign-in session ended");
  if (active || attachment)
    throw new Error("Detach Storage sync before starting an initial exchange.");
  const pending: Exchange = { controller: new AbortController() };
  active = pending;
  const { signal } = pending.controller;
  const checkActive = () => !signal.aborted && authState.hasVerifiedToken(expected);
  try {
    await closingAttachment;
    if (!checkActive()) throw new Error("Sign-in session ended");
    const database = await openSharedDatabase();
    try {
      if (!checkActive()) throw new Error("Sign-in session ended");
      return await run(database, signal);
    } finally {
      database.close();
    }
  } finally {
    active = undefined;
  }
}

function restoreRemoteDatabase(expected: Session, approval: SqlRestoreApproval) {
  return withExchange(expected, (database, signal) => approval.approve(database, signal));
}

function uploadLocalDatabase(
  expected: Session,
  reviewed: ReturnType<typeof firstUpload>["destination"]
) {
  return withExchange(expected, async (database, signal) => {
    const upload = firstUpload(expected);
    if (upload.destination !== reviewed) throw new Error("Review the sync destination again.");
    await upload.approve(database, signal);
  });
}

function cancelExchange() {
  active?.controller.abort();
  const previous = attachment;
  attachment = undefined;
  syncStatus = undefined;
  if (previous) {
    const closed = previous.sync.close().finally(() => {
      previous.database.close();
      if (closingAttachment === closed) closingAttachment = undefined;
    });
    closingAttachment = closed;
  }
  return closingAttachment;
}

function watchDetach() {
  const channel = new BroadcastChannel(bindingLock);
  channel.onmessage = () => void cancelExchange();
  return () => channel.close();
}

function attachmentKey(owner: string) {
  return `${bindingLock}:attached:${owner}`;
}

function attachmentPermission(expected: Session, revision: string) {
  return JSON.stringify([1, expected.loginState, revision]);
}

function isAttached(binding: { namespace: string; confirmationId: string }, expected: Session) {
  const key = attachmentKey(binding.namespace);
  try {
    return localStorage.getItem(key) === attachmentPermission(expected, binding.confirmationId);
  } catch {
    return false;
  }
}

function attach(expected: Session, revision: string) {
  const key = attachmentKey(namespace(expected));
  localStorage.setItem(key, attachmentPermission(expected, revision));
}

function detach(expected: Session) {
  void cancelExchange();
  const key = attachmentKey(namespace(expected));
  const cleared = clearLocal(key);
  clearPendingConfirmation(expected);
  const channel = new BroadcastChannel(bindingLock);
  try {
    channel.postMessage("detach");
  } finally {
    channel.close();
  }
  return cleared;
}

async function setDetached(expected: Session, detached: boolean) {
  if (authState.session !== expected) throw new Error("Sign-in session changed.");
  if (detached) {
    if (!detach(expected))
      throw new Error("Could not save detachment. Sync stays disabled in this tab.");
    return;
  }
  if (attachment) {
    if (attachment.session === expected) return;
    throw new Error("Detach the active Storage sync before reattaching.");
  }
  if (active) throw new Error("A sync exchange is already in progress");
  const pending: Exchange = { controller: new AbortController() };
  active = pending;
  const signal = AbortSignal.any([pending.controller.signal, AbortSignal.timeout(bindingTimeout)]);
  try {
    await closingAttachment;
    await navigator.locks.request(bindingLock, { signal }, async () => {
      const database = await openSharedDatabase();
      try {
        const record = await readSqlSyncBinding(database);
        signal.throwIfAborted();
        if (!authState.hasVerifiedToken(expected)) throw new Error("Sign-in session changed.");
        if (!record || record.namespace !== namespace(expected))
          throw new Error("The Storage binding changed. Check the destination before reattaching.");
        const checkActive = () =>
          authState.hasVerifiedToken(expected) && isAttached(record, expected);
        const client = storageAccess(expected, checkActive);
        // Saved permission alone is never authority to start in a new runtime.
        attach(expected, record.confirmationId);
        let sync: SqlResourceSync | undefined;
        sync = await activateSqlSync(
          database,
          {
            ...syncDestination(expected),
            clientId: expected.clientId,
            loginState: expected.loginState,
            checkActive,
          },
          client,
          {
            signal: pending.controller.signal,
            onStatus(status) {
              if (sync && attachment?.sync === sync) syncStatus = status;
            },
          }
        );
        if (signal.aborted || !checkActive()) {
          await sync.close();
          throw new Error("Storage attachment changed. Reattach before syncing.");
        }
        syncStatus = { status: "syncing" };
        attachment = { session: expected, sync, database };
      } finally {
        if (attachment?.database !== database) database.close();
      }
    });
  } finally {
    active = undefined;
  }
}

async function signOut(expected: Session) {
  if (authState.session !== expected) return;
  try {
    detach(expected);
  } finally {
    await authState.logout();
  }
}

async function closeSync(): Promise<void> {
  await cancelExchange();
}

export const syncStateModule = {
  closeSync,
  inspectRestore,
  mergeDatabases,
  resolvePendingMerge,
  getBinding,
  retryBindingSave,
  clearPendingConfirmation,
  watchDetach,
  setDetached,
  signOut,
  getSyncStatus,
  syncBoundDatabase(session: Session) {
    if (attachment?.session !== session) throw new Error("Storage sync is detached.");
    return attachment.sync.sync();
  },
  restoreRemoteDatabase,
  reviewFirstUpload: (session: Session) => firstUpload(session).destination,
  uploadLocalDatabase,
};
