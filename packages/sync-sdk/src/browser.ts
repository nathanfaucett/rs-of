// Browser implementation of @ofsdk/sync-sdk

import { Database } from "@ofsdk/sql";
import { type SqlDatabaseHandle, StorageClient } from "@ofsdk/storage-client";
import { type StoreIdentity, SyncClient, type SyncClientOptions } from "@ofsdk/storage-sync-client";
import { BehaviorSubject, type Observable, Subject } from "rxjs";
import type {
  ChangeEvent,
  DatabaseHandle,
  QueryResult,
  SyncConfig,
  SyncOptions,
  SyncSDK,
  SyncState,
} from "./core";
import { execute } from "./sql";
import { SqlSyncLifecycle } from "./sql-sync-lifecycle";

export { SyncError } from "@ofsdk/storage-sync-client";
export {
  activateSqlSync,
  type SqlResourceSyncStatus,
  startSqlResourceSync,
} from "./sql-established-sync";
export {
  BindingSaveError,
  createSqlFirstUpload,
  encodeSqlSyncBinding,
  InvalidSqlSyncBindingError,
  readSqlSyncBinding,
  sqlSyncNamespace,
  type VerifiedSqlSyncContext,
} from "./sql-first-upload";
export { createSqlMerge, hasPendingSqlMerge, type SqlMergeApproval } from "./sql-merge";
export { createSqlRestore, type SqlRestoreApproval } from "./sql-restore";
export {
  createSqlResourceSync,
  type SqlResourceSync,
  type SqlResourceSyncOptions,
} from "./sql-sync-lifecycle";

/** Document type that must have an id property for database operations. */
type WithId = { id: string; [key: string]: unknown };

/** Browser sync SDK implementation */
export class BrowserSyncSDK implements SyncSDK {
  private storageClient: StorageClient;
  private config: SyncConfig;
  private databases = new Map<string, BrowserDatabaseHandle<unknown>>();
  private _globalState$ = new BehaviorSubject<SyncState>({
    status: "disconnected",
    version: 0,
    vectorClock: {},
  });
  public readonly state$ = this._globalState$.asObservable();

  constructor(config: SyncConfig) {
    this.config = config;
    const idp = new URL(config.apiUrl);
    idp.pathname = idp.pathname.replace(/\/storage\/?$/, "/idp");
    this.storageClient = new StorageClient({
      idpBaseUrl: idp,
      storageBaseUrl: config.apiUrl,
      clientId: config.clientId,
      bearerToken: config.getToken,
      fetch: (input, init) => fetch(input, { ...init, credentials: "omit", redirect: "error" }),
    });
    // Provide Storage capability token exchange using the StorageClient
    const storageClient = this.storageClient;
    config.getStorageToken = async (resource: string, actions: ("read" | "write")[]) =>
      storageClient.getStorageToken(resource, actions);
  }

  /** SQL database sync */
  sql = {
    open: async (databaseId: string): Promise<DatabaseHandle> => {
      const existing = this.databases.get(databaseId);
      if (existing && !existing.isClosed) return existing;

      const handle = await this.storageClient.openSqlDatabase(databaseId);
      return this.openOwnedSqlHandle(handle, databaseId);
    },

    create: async (name: string): Promise<DatabaseHandle> => {
      return this.openOwnedSqlHandle(await this.storageClient.createSqlDatabase(name));
    },

    list: async () => {
      const resources = await this.storageClient.listSqlDatabases();
      return resources.map((r) => ({ id: r.id, name: r.name ?? null }));
    },
  };

  private async openOwnedSqlHandle(
    handle: SqlDatabaseHandle,
    cacheKey = handle.id
  ): Promise<DatabaseHandle> {
    const database = await Database.open(handle.id);
    const { apiUrl, getStorageToken } = this.config;
    const dbHandle = new BrowserDatabaseHandle(
      database,
      { ...handle.identity, creationEpoch: 0n, schemaFingerprint: new Uint8Array(32) },
      {
        storageApiUrl: apiUrl,
        tokenProvider: () => getStorageToken("storage:sync", ["read", "write"]),
      },
      true
    );
    this.databases.set(cacheKey, dbHandle);
    return dbHandle;
  }

  /** Remote KV stores are not supported. */
  kv = {
    open: (storeId: string) => this.storageClient.openKvStore(storeId),
    create: (name: string) => this.storageClient.createKvStore(name),
    list: () => this.storageClient.listKvStores(),
  };

  /** Remote filesystem catalog access only. */
  fs = {
    open: async (_fsId: string): Promise<never> => {
      throw new Error("Filesystem replication is not supported");
    },

    create: async (_name: string): Promise<never> => {
      throw new Error("Filesystem replication is not supported");
    },

    list: async () => {
      const resources = await this.storageClient.listFileSystems();
      return resources.map((r) => ({ id: r.id, name: r.name ?? null }));
    },
  };

  async close(): Promise<void> {
    for (const db of this.databases.values()) {
      await db.close();
    }
    this.databases.clear();
    this._globalState$.complete();
  }
}

/**
 * Wrap a caller-owned database for an established replica of the given Storage Resource.
 * This does not open storage, authorize, or start sync. Explicit `sync()` is bidirectional
 * and must not be used for first upload or to join independent histories. `close()`
 * stops this handle's sync without closing the original database.
 */
export function createEstablishedSqlHandle(
  database: Database,
  identity: StoreIdentity,
  options: SyncClientOptions
): DatabaseHandle {
  return new BrowserDatabaseHandle(database, identity, options, false);
}

/** Browser SQL database handle */
class BrowserDatabaseHandle<T = unknown> implements DatabaseHandle<T> {
  private _changes$ = new Subject<ChangeEvent<T>>();
  private _state$ = new BehaviorSubject<SyncState>({
    status: "disconnected",
    version: 0,
    vectorClock: {},
  });
  private lifecycle: SqlSyncLifecycle | null = null;
  private closed: boolean = false;

  private readonly database: Database;
  private readonly identity: StoreIdentity;
  private readonly options: SyncClientOptions;
  private readonly ownsDatabase: boolean;

  constructor(
    database: Database,
    identity: StoreIdentity,
    options: SyncClientOptions,
    ownsDatabase: boolean
  ) {
    this.database = database;
    this.identity = {
      storeId: identity.storeId,
      replicaId: identity.replicaId,
      creationEpoch: identity.creationEpoch,
      schemaFingerprint: new Uint8Array(identity.schemaFingerprint),
    };
    this.options = { storageApiUrl: options.storageApiUrl, tokenProvider: options.tokenProvider };
    this.ownsDatabase = ownsDatabase;
  }

  get id(): string {
    return this.identity.storeId;
  }

  get isClosed(): boolean {
    return this.closed;
  }

  async execute(sql: string, params?: unknown[]): Promise<QueryResult> {
    if (this.closed) throw new Error("Database closed");
    return execute(this.database, sql, params);
  }

  get changes$(): Observable<ChangeEvent<T>> {
    return this._changes$.asObservable();
  }

  async upsert(doc: T): Promise<void> {
    const withId = doc as WithId;
    const { id, ...rest } = withId;
    const keys = Object.keys(rest);
    const columns = keys.join(", ");
    const values = keys.map((k) => rest[k]);
    const placeholders = values.map(() => "?").join(", ");
    const sql = `INSERT OR REPLACE INTO data (id, ${columns}) VALUES (?, ${placeholders})`;
    await this.execute(sql, [id, ...values]);
    this._changes$.next({ type: "local-upsert", doc, version: Date.now() });
  }

  async delete(id: string): Promise<void> {
    await this.execute("DELETE FROM data WHERE id = ?", [id]);
    this._changes$.next({ type: "local-delete", id, version: Date.now() });
  }

  get state$(): Observable<SyncState> {
    return this._state$.asObservable();
  }

  sync(_options?: SyncOptions): Promise<void> {
    if (this.closed) return Promise.resolve();
    return this.getSyncLifecycle().sync();
  }

  async close(): Promise<void> {
    if (this.closed) return;
    this.closed = true;
    await this.lifecycle?.close();
    if (this.ownsDatabase) this.database.close();
    this._changes$.complete();
    this._state$.complete();
  }

  private getSyncLifecycle(): SqlSyncLifecycle {
    if (this.lifecycle) return this.lifecycle;
    this.lifecycle = new SqlSyncLifecycle(
      this.database,
      new SyncClient(this.options),
      this.identity,
      {
        connecting: () => this._state$.next({ ...this._state$.value, status: "connecting" }),
        synced: () => this._state$.next({ ...this._state$.value, status: "synced" }),
        failed: (error) =>
          this._state$.next({
            ...this._state$.value,
            status: "error",
            error,
          }),
      }
    );
    return this.lifecycle;
  }
}

/** Create sync SDK instance for browser */
export async function createSync(config: SyncConfig): Promise<SyncSDK> {
  const sdk = new BrowserSyncSDK(config);
  return sdk;
}
