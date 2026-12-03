import {
  activateSqlSync,
  createSqlFirstUpload,
  createSqlMerge,
  createSqlRestore,
  readSqlSyncBinding,
  type SqlResourceSync,
  type SqlResourceSyncStatus,
  sqlSyncNamespace,
} from "@ofsdk/sync-sdk/browser";
import { authState } from "$lib/auth/auth.svelte";
import { vaultHistoryRecords } from "$lib/vault/history-records";
import { openSharedDatabase, SHARED_DB_NAME } from "$lib/vault/storage/shared-database";
import { validateVaultDatabase } from "$lib/vault/storage/validate-vault-database";
import { StorageClient } from "../../../../../../packages/storage-client/src/index";
import { vaultStateModule } from "./vault.svelte";

type Session = NonNullable<typeof authState.session>;
type Status = SqlResourceSyncStatus | { status: "connecting" | "idle" | "different-account" };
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
const creationKey = "password-manager-local-v1";
const databaseName = SHARED_DB_NAME;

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
      const binding = await readSqlSyncBinding(database);
      if (binding && binding.namespace !== sqlSyncNamespace(context)) {
        if (current === run) status = { status: "different-account" };
        return;
      }
      if (!binding) {
        const options = { creationKey, databaseName, validate: validateVaultDatabase };
        const upload = createSqlFirstUpload(context, client, {
          ...options,
          name: "Password Manager local database",
        });
        const merge = createSqlMerge(context, client, { ...options, records: vaultHistoryRecords });
        const pending = merge.pending();
        let refresh = false;
        if (pending?.status === "merge-different-account") {
          if (current === run) status = { status: "different-account" };
          return;
        }
        if (pending && !pending.canRetry) await merge.resolve(database, signal);
        if (pending?.canRetry) {
          await merge.retry(database, signal);
          refresh = true;
        } else if (upload.hasPendingSave()) {
          await upload.retrySave(database, signal);
        } else if (await database.initialRestoreIsEligible()) {
          const restore = await createSqlRestore(context, client, options).review(signal);
          if (!restore) {
            if (current === run) status = { status: "idle" };
            return;
          }
          await restore.approve(database, signal);
          refresh = true;
        } else {
          const candidate = await merge.review(database, signal);
          if (candidate) {
            try {
              await candidate.approve(database, signal);
              refresh = true;
            } finally {
              candidate.decline();
            }
          } else {
            await upload.approve(database, signal);
          }
        }
        if (refresh && checkActive()) await vaultStateModule.refreshVaultSelector();
      }
      signal.throwIfAborted();
      run.sync = await activateSqlSync(database, context, client, {
        signal,
        onStatus(next) {
          if (current === run) status = next;
        },
      });
      run.closeDatabase = () => database.close();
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
