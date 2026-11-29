import type { Database } from "@ofsdk/sql";
import type { StorageClient } from "@ofsdk/storage-client";
import { SyncError } from "@ofsdk/storage-sync-client";
import { createSqlResourceSync } from "./sql-sync-lifecycle";

export type SqlSyncDestination = {
  issuer: string;
  storage: string;
  application: string;
  subject: string;
};

export type VerifiedSqlSyncContext = SqlSyncDestination & {
  clientId: string;
  loginState: string;
  checkActive: () => boolean;
};

type UploadStorage = Pick<
  StorageClient,
  "findSqlDatabaseByCreationKey" | "listSqlDatabases" | "ensureDatabase" | "getStorageToken"
>;

type Binding = {
  namespace: string;
  id: string;
  confirmationId: string;
  // Retain the exact current tag format without accepting upgrade state.
  verification: [];
};

type Receipt = { binding: Binding; loginState: string; clientId: string; creationKey: string };

export function sqlSyncNamespace({ issuer, storage, application, subject }: SqlSyncDestination) {
  return JSON.stringify([issuer, storage, application, subject]);
}

export function encodeSqlSyncBinding(binding: Binding): Uint8Array {
  return new TextEncoder().encode(JSON.stringify(binding));
}

function nonempty(value: unknown): value is string {
  return typeof value === "string" && value.length > 0;
}

function isBinding(value: unknown): value is Binding {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return false;
  const { namespace, id, confirmationId, verification } = value as Partial<Binding>;
  if (
    Object.keys(value).length !== 4 ||
    !nonempty(namespace) ||
    typeof id !== "string" ||
    !/^[\da-f]{8}(?:-[\da-f]{4}){3}-[\da-f]{12}$/i.test(id) ||
    !nonempty(confirmationId) ||
    !Array.isArray(verification) ||
    verification.length !== 0
  )
    return false;
  const parts: unknown = JSON.parse(namespace);
  return (
    Array.isArray(parts) &&
    parts.length === 4 &&
    parts.every(nonempty) &&
    JSON.stringify(parts) === namespace
  );
}

export class InvalidSqlSyncBindingError extends Error {
  constructor(options?: ErrorOptions) {
    super("Invalid local Storage binding. Your data is still local.", options);
  }
}

export async function readSqlSyncBinding(database: Database) {
  const tag = await database.initialRestoreTag();
  if (!tag) return undefined;
  try {
    const value: unknown = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(tag));
    if (isBinding(value)) return { ...value, tag };
  } catch (cause) {
    throw new InvalidSqlSyncBindingError({ cause });
  }
  throw new InvalidSqlSyncBindingError();
}

export class BindingSaveError extends Error {}

/** Capture a verified login and a destination for explicit approval. No I/O occurs here. */
export function createSqlFirstUpload(
  context: VerifiedSqlSyncContext,
  storageAccess: UploadStorage,
  {
    creationKey,
    name,
    databaseName,
    checkLocal,
  }: {
    creationKey: string;
    name: string;
    databaseName: string;
    checkLocal?: () => Promise<void>;
  }
) {
  const { issuer, storage, application, subject, loginState, clientId, checkActive } = context;
  const destination = Object.freeze({ issuer, storage, application, subject, name });
  const namespace = sqlSyncNamespace(destination);
  const replicaLock = `${databaseName}:storage-binding`;
  const receiptKey = `${replicaLock}:upload-receipt`;
  let memoryReceipt: Receipt | null | undefined;
  let reviewedId: string | undefined;

  function readReceipt(): Receipt | undefined {
    try {
      const value: Receipt | null =
        memoryReceipt === undefined
          ? JSON.parse(localStorage.getItem(receiptKey) ?? "null")
          : memoryReceipt;
      if (
        value &&
        Object.keys(value).length === 4 &&
        value.loginState === loginState &&
        value.clientId === clientId &&
        value.creationKey === creationKey &&
        isBinding(value.binding) &&
        value.binding.namespace === namespace
      )
        return value;
    } catch {
      // Unreadable metadata cannot confirm publication.
    }
    return undefined;
  }

  function clearReceipt() {
    if (!readReceipt()) return;
    memoryReceipt = null;
    try {
      localStorage.removeItem(receiptKey);
    } catch {
      // The receipt cannot authorize another login, even if removal fails.
    }
  }

  function requireDatabase(database: Database) {
    if (database.storageName !== databaseName)
      throw new Error("This authorization is for a different local database.");
  }

  function requireActive(signal: AbortSignal) {
    if (signal.aborted || !checkActive()) throw new SyncError("cancelled", "Sign-in session ended");
  }

  async function save(database: Database, signal: AbortSignal) {
    requireActive(signal);
    const receipt = readReceipt();
    if (!receipt)
      throw new BindingSaveError("There is no verified upload to save for this login session.");
    const canSave = () => !signal.aborted && checkActive();
    try {
      if (
        await database.replaceInitialRestoreTag(
          undefined,
          encodeSqlSyncBinding(receipt.binding),
          canSave
        )
      ) {
        clearReceipt();
        requireActive(signal);
        return;
      }
    } catch (cause) {
      requireActive(signal);
      throw new BindingSaveError(
        "Storage confirmed publication, but the local binding could not be saved. Retry the local save.",
        { cause }
      );
    }
    throw new BindingSaveError(
      "Storage confirmed publication, but a competing local binding was kept."
    );
  }

  return {
    destination,
    hasPendingSave: () => checkActive() && readReceipt() !== undefined,
    clearReceipt,
    async retrySave(database: Database, signal = AbortSignal.timeout(2_000)): Promise<void> {
      await navigator.locks.request(replicaLock, { signal }, () => {
        requireDatabase(database);
        return save(database, signal);
      });
    },
    async approve(database: Database, signal = new AbortController().signal): Promise<void> {
      await navigator.locks.request(replicaLock, { signal }, async () => {
        requireDatabase(database);
        requireActive(signal);
        if (await readSqlSyncBinding(database))
          throw new Error("This database already has a Storage destination.");
        if (readReceipt())
          throw new BindingSaveError("Storage confirmed publication. Retry the local save.");
        if (await database.initialRestoreIsEligible())
          throw new Error("There is no local database to upload.");
        await checkLocal?.();
        requireActive(signal);
        const current = await storageAccess.findSqlDatabaseByCreationKey(creationKey, signal);
        requireActive(signal);
        if (reviewedId && current?.id !== reviewedId)
          throw new Error("The Storage destination changed. First upload was not started.");
        if (current) reviewedId = current.id;
        const databases = await storageAccess.listSqlDatabases(signal);
        requireActive(signal);
        if (databases.some(({ id }) => id !== current?.id))
          throw new Error("This account has another SQL Resource. First upload was not started.");
        const { id } =
          current ?? (await storageAccess.ensureDatabase({ creationKey, name }, signal));
        requireActive(signal);
        reviewedId = id;
        const sync = createSqlResourceSync(
          database,
          {
            storeId: id,
            replicaId: crypto.randomUUID(),
            creationEpoch: 0n,
            schemaFingerprint: new Uint8Array(32),
          },
          {
            mode: "first-upload",
            storageApiUrl: storage,
            checkActive: () => !signal.aborted && checkActive(),
            tokenProvider: (attempt) =>
              storageAccess.getStorageToken("storage:sync", ["read", "write"], attempt),
          }
        );
        const cancel = () => void sync.close();
        signal.addEventListener("abort", cancel, { once: true });
        try {
          await sync.sync();
          requireActive(signal);
          const receipt: Receipt = {
            binding: { namespace, id, confirmationId: crypto.randomUUID(), verification: [] },
            loginState,
            clientId,
            creationKey,
          };
          try {
            localStorage.setItem(receiptKey, JSON.stringify(receipt));
            memoryReceipt = undefined;
          } catch {
            memoryReceipt = receipt;
          }
          await save(database, signal);
        } finally {
          signal.removeEventListener("abort", cancel);
          await sync.close();
        }
      });
    },
  };
}
