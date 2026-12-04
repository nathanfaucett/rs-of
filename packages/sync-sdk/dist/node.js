// Node.js implementation of @ofsdk/sync-sdk
import { EventEmitter } from "node:events";
import { Database } from "@ofsdk/sql";
import { StorageClient } from "@ofsdk/storage-client";
import { SyncClient } from "@ofsdk/storage-sync-client";
import { BehaviorSubject, Subject } from "rxjs";
import { execute } from "./sql";
import { SqlSyncLifecycle } from "./sql-sync-lifecycle";
/** Node.js sync SDK implementation */
export class NodeSyncSDK extends EventEmitter {
    storageClient;
    config;
    databases = new Map();
    _globalState$ = new BehaviorSubject({
        status: "disconnected",
        version: 0,
        vectorClock: {},
    });
    state$ = this._globalState$.asObservable();
    constructor(config) {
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
        open: async (databaseId) => {
            const existing = this.databases.get(databaseId);
            if (existing)
                return existing;
            const handle = await this.storageClient.openSqlDatabase(databaseId);
            const sqlDatabase = await Database.open(handle.id);
            const storeIdentity = {
                storeId: handle.identity.storeId,
                replicaId: handle.identity.replicaId,
                creationEpoch: 0n,
                schemaFingerprint: new Uint8Array(32),
            };
            const dbHandle = new NodeDatabaseHandle({ sqlDatabase, resourceId: handle.id, storeIdentity }, this.config);
            this.databases.set(databaseId, dbHandle);
            return dbHandle;
        },
        create: async (name) => {
            const handle = await this.storageClient.createSqlDatabase(name);
            const sqlDatabase = await Database.open(handle.id);
            const storeIdentity = {
                storeId: handle.identity.storeId,
                replicaId: handle.identity.replicaId,
                creationEpoch: 0n,
                schemaFingerprint: new Uint8Array(32),
            };
            const dbHandle = new NodeDatabaseHandle({ sqlDatabase, resourceId: handle.id, storeIdentity }, this.config);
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
        open: (storeId, signal) => this.storageClient.openKvStore(storeId, signal),
        create: (name, signal) => this.storageClient.createKvStore(name, signal),
        list: (signal) => this.storageClient.listKvStores(signal),
    };
    /** Remote filesystem catalog access only. */
    fs = {
        open: async (_fsId) => {
            throw new Error("Filesystem replication is not supported");
        },
        create: async (_name) => {
            throw new Error("Filesystem replication is not supported");
        },
        list: async () => {
            const resources = await this.storageClient.listFileSystems();
            return resources.map((r) => ({ id: r.id, name: r.name ?? null }));
        },
    };
    async close() {
        for (const db of this.databases.values()) {
            await db.close();
        }
        this.databases.clear();
        this._globalState$.complete();
    }
}
/** Node.js SQL database handle */
class NodeDatabaseHandle {
    _changes$ = new Subject();
    _state$ = new BehaviorSubject({
        status: "disconnected",
        version: 0,
        vectorClock: {},
    });
    sqlDatabase = null;
    syncClient = null;
    lifecycle = null;
    closed = false;
    handle;
    config;
    constructor(handle, config) {
        this.handle = handle;
        this.config = config;
        this.sqlDatabase = handle.sqlDatabase;
    }
    get id() {
        return this.handle.resourceId;
    }
    async execute(sql, params) {
        if (!this.sqlDatabase)
            throw new Error("Database closed");
        return execute(this.sqlDatabase, sql, params);
    }
    get changes$() {
        return this._changes$.asObservable();
    }
    async upsert(doc) {
        const withId = doc;
        const { id, ...rest } = withId;
        const keys = Object.keys(rest);
        const columns = keys.join(", ");
        const values = keys.map((k) => rest[k]);
        const placeholders = values.map(() => "?").join(", ");
        const sqlQuery = `INSERT OR REPLACE INTO data (id, ${columns}) VALUES (?, ${placeholders})`;
        await this.execute(sqlQuery, [id, ...values]);
        this._changes$.next({ type: "local-upsert", doc, version: Date.now() });
    }
    async delete(id) {
        await this.execute("DELETE FROM data WHERE id = ?", [id]);
        this._changes$.next({ type: "local-delete", id, version: Date.now() });
    }
    get state$() {
        return this._state$.asObservable();
    }
    sync(_options) {
        if (!this.sqlDatabase || this.closed)
            return Promise.resolve();
        return this.getSyncLifecycle().sync();
    }
    async close() {
        this.closed = true;
        await this.lifecycle?.close();
        this._changes$.complete();
        this._state$.complete();
    }
    getSyncLifecycle() {
        if (this.lifecycle)
            return this.lifecycle;
        const client = this.getSyncClient();
        this.lifecycle = new SqlSyncLifecycle(this.handle.sqlDatabase, client, this.handle.storeIdentity, {
            connecting: () => this._state$.next({ ...this._state$.value, status: "connecting" }),
            synced: () => this._state$.next({ ...this._state$.value, status: "synced" }),
            failed: (error) => this._state$.next({
                ...this._state$.value,
                status: "error",
                error,
            }),
        });
        return this.lifecycle;
    }
    getSyncClient() {
        if (this.syncClient)
            return this.syncClient;
        this.syncClient = new SyncClient({
            storageApiUrl: this.config.apiUrl,
            tokenProvider: () => this.config.getToken(),
        });
        return this.syncClient;
    }
}
/** Create sync SDK instance for Node.js */
export async function createSync(config) {
    const sdk = new NodeSyncSDK(config);
    return sdk;
}
//# sourceMappingURL=node.js.map