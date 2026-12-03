import {
  createSqlNamedSync,
  type SqlResourceSync,
  type SqlResourceSyncStatus,
} from "@ofsdk/sync-sdk/browser";
import { authState } from "$lib/auth/auth.svelte";
import { vaultHistoryRecords } from "$lib/vault/history-records";
import { openSharedDatabase, SHARED_DB_NAME } from "$lib/vault/storage/shared-database";
import { validateVaultDatabase } from "$lib/vault/storage/validate-vault-database";
import { StorageClient } from "../../../../../../packages/storage-client/src/index";
import { vaultStateModule } from "./vault.svelte";

type Session = NonNullable<typeof authState.session>;
type Status = SqlResourceSyncStatus | { status: "connecting" | "idle" };
let status = $state.raw<Status>({ status: "idle" });
let current:
  | {
      session: Session;
      controller: AbortController;
      operation: Promise<void> | undefined;
      sync?: SqlResourceSync;
      closeDatabase?: () => void;
    }
  | undefined;
let closing: Promise<void> | undefined;
let signingOut = false;
const databaseName = SHARED_DB_NAME;
const creationKey = databaseName;

function synchronize(localChanged = false): Promise<void> | undefined {
  const session = authState.session;
  if (signingOut || !session || !authState.hasVerifiedToken(session)) return;
  if (current?.session === session) {
    if (current.operation) {
      const pending = current;
      return localChanged
        ? current.operation.then(() => {
            return current === pending && !pending.sync ? synchronize() : undefined;
          })
        : current.operation;
    }
    if (current.sync) return current.sync.sync().catch(() => {});
  } else if (current) {
    void closeSync();
  }
  const run: NonNullable<typeof current> = {
    session,
    controller: new AbortController(),
    operation: undefined,
  };
  current = run;
  status = { status: "connecting" };
  const { signal } = run.controller;
  const checkActive = () => !signal.aborted && authState.hasVerifiedToken(session);
  const context = {
    issuer: session.issuer,
    storage: session.storage,
    application: session.applicationUri,
    subject: session.user.sub,
    clientId: session.clientId,
    loginState: session.loginState,
    checkActive,
  };
  const client = new StorageClient({
    idpBaseUrl: session.idp,
    storageBaseUrl: session.storage,
    clientId: session.clientId,
    async bearerToken(attempt) {
      if (!checkActive()) throw new Error("Sign-in session ended");
      const token = await authState.getAccessToken(session, attempt);
      if (!checkActive()) throw new Error("Sign-in session ended");
      return token;
    },
    fetch(input, init) {
      if (!checkActive()) throw new Error("Sign-in session ended");
      return fetch(input, { ...init, credentials: "omit", redirect: "error" });
    },
  });
  run.operation = (async () => {
    await closing;
    signal.throwIfAborted();
    const database = await openSharedDatabase();
    try {
      signal.throwIfAborted();
      const connection = await createSqlNamedSync(database, context, client, {
        creationKey,
        databaseName,
        name: "Password Manager local database",
        records: vaultHistoryRecords,
        validate: validateVaultDatabase,
        signal,
        onStatus(next) {
          if (current === run) status = next;
        },
      });
      if (!connection.sync) {
        if (current === run) status = { status: "idle" };
        return;
      }
      run.sync = connection.sync;
      run.closeDatabase = () => database.close();
      if (connection.restored && checkActive()) await vaultStateModule.refreshVaultSelector();
    } finally {
      if (!run.sync) database.close();
    }
  })()
    .catch((cause: unknown) => {
      if (current === run && !signal.aborted) {
        status = {
          status: "error",
          error:
            cause instanceof Error
              ? cause
              : new Error("Sync stopped. Local vaults are still available."),
        };
      }
    })
    .finally(() => {
      run.operation = undefined;
    });
  return run.operation;
}

function closeSync() {
  const previous = current;
  current = undefined;
  status = { status: "idle" };
  if (!previous) return closing;
  previous.controller.abort();
  const done = (async () => {
    await previous.operation;
    try {
      await previous.sync?.close();
    } finally {
      previous.closeDatabase?.();
    }
  })().finally(() => {
    if (closing === done) closing = undefined;
  });
  closing = done;
  return done;
}

export const syncStateModule = {
  get status() {
    return status;
  },
  synchronize,
  closeSync,
  async signOut() {
    signingOut = true;
    try {
      await closeSync();
      await authState.logout();
    } finally {
      signingOut = false;
    }
  },
};
