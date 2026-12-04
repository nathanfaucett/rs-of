// Node.js implementation of @ofsdk/sync-sdk

import { EventEmitter } from "node:events";
import { Database } from "@ofsdk/sql";
import { StorageClient } from "@ofsdk/storage-client";
import { type StoreIdentity, SyncClient } from "@ofsdk/storage-sync-client";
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

/** Document type that must have an id property for database operations. */
type WithId = { id: string; [key: string]: unknown };

/** Node.js sync SDK implementation */
export class NodeSyncSDK extends EventEmitter implements SyncSDK {
  private storageClient: StorageClient;
  private config: SyncConfig;
  private databases = new Map<string, NodeDatabaseHandle<unknown>>();
  private _globalState$ = new BehaviorSubject<SyncState>({
    status: "disconnected",
    version: 0,
    vectorClock: {},
  });
  public readonly state$ = this._globalState$.asObservable();

  constructor(config: SyncConfig) {
    super();
    this.config = config;
    this.storageClient = new StorageClient({
      idpBaseUrl: config.apiUrl.replace("/storage", "/idp"),
      storageBaseUrl: config.apiUrl,
      clientId: config.clientId,
      bearerToken: config.getToken,
    });
  }

  /** SQL database sync */
  sql = {
    open: async (databaseId: string): Promise<DatabaseHandle> => {
      const existing = this.databases.get(databaseId);
      if (existing) return existing;

      const handle = await this.storageClient.openSqlDatabase(databaseId);
      const sqlDatabase = await Database.open(handle.id);
      const storeIdentity: StoreIdentity = {
        storeId: handle.identity.storeId,
        replicaId: handle.identity.replicaId,
        creationEpoch: 0n,
        schemaFingerprint: new Uint8Array(32),
      };
      const dbHandle = new NodeDatabaseHandle(
        { sqlDatabase, resourceId: handle.id, storeIdentity },
        this.config
      );
      this.databases.set(databaseId, dbHandle);
      return dbHandle;
    },

    create: async (name: string): Promise<DatabaseHandle> => {
      const handle = await this.storageClient.createSqlDatabase(name);
      const sqlDatabase = await Database.open(handle.id);
      const storeIdentity: StoreIdentity = {
        storeId: handle.identity.storeId,
        replicaId: handle.identity.replicaId,
        creationEpoch: 0n,
        schemaFingerprint: new Uint8Array(32),
      };
      const dbHandle = new NodeDatabaseHandle(
        { sqlDatabase, resourceId: handle.id, storeIdentity },
        this.config
      );
      this.databases.set(handle.id, dbHandle);
      return dbHandle;
    },

    list: async () => {
      const resources = await this.storageClient.listSqlDatabases();
      return resources.map((r) => ({ id: r.id, name: r.name ?? null }));
    },
  };

  /** Remote KV catalog access only. */
  kv = {
    open: (storeId: string, signal?: AbortSignal) =>
      this.storageClient.openKvStore(storeId, signal),
    create: (name?: string, signal?: AbortSignal) => this.storageClient.createKvStore(name, signal),
    list: (signal?: AbortSignal) => this.storageClient.listKvStores(signal),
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

/** Node.js SQL database handle */
class NodeDatabaseHandle<T = unknown> implements DatabaseHandle<T> {
  private _changes$ = new Subject<ChangeEvent<T>>();
  private _state$ = new BehaviorSubject<SyncState>({
    status: "disconnected",
    version: 0,
    vectorClock: {},
  });
  private sqlDatabase: Database | null = null;
  private syncClient: SyncClient | null = null;
  private lifecycle: SqlSyncLifecycle | null = null;
  private closed = false;
  private handle: {
    sqlDatabase: Database;
    resourceId: string;
    storeIdentity: StoreIdentity;
  };
  private config: SyncConfig;

  constructor(
    handle: {
      sqlDatabase: Database;
      resourceId: string;
      storeIdentity: StoreIdentity;
    },
    config: SyncConfig
  ) {
    this.handle = handle;
    this.config = config;
    this.sqlDatabase = handle.sqlDatabase;
  }

  get id(): string {
    return this.handle.resourceId;
  }

  async execute(sql: string, params?: unknown[]): Promise<QueryResult> {
    if (!this.sqlDatabase) throw new Error("Database closed");
    return execute(this.sqlDatabase, sql, params);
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
    const sqlQuery = `INSERT OR REPLACE INTO data (id, ${columns}) VALUES (?, ${placeholders})`;
    await this.execute(sqlQuery, [id, ...values]);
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
    if (!this.sqlDatabase || this.closed) return Promise.resolve();
    return this.getSyncLifecycle().sync();
  }

  async close(): Promise<void> {
    this.closed = true;
    await this.lifecycle?.close();
    this._changes$.complete();
    this._state$.complete();
  }

  private getSyncLifecycle(): SqlSyncLifecycle {
    if (this.lifecycle) return this.lifecycle;
    const client = this.getSyncClient();
    this.lifecycle = new SqlSyncLifecycle(
      this.handle.sqlDatabase,
      client,
      this.handle.storeIdentity,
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

  private getSyncClient(): SyncClient {
    if (this.syncClient) return this.syncClient;
    this.syncClient = new SyncClient({
      storageApiUrl: this.config.apiUrl,
      tokenProvider: () => this.config.getToken(),
    });
    return this.syncClient;
  }
}

/** Create sync SDK instance for Node.js */
export async function createSync(config: SyncConfig): Promise<SyncSDK> {
  const sdk = new NodeSyncSDK(config);
  return sdk;
}
