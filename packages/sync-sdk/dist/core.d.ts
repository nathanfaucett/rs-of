/** Sync configuration */
export interface SyncConfig {
    /** Storage service API URL */
    apiUrl: string;
    /** OAuth Client ID */
    clientId: string;
    /** User ID */
    userId: string;
    /** Function to get sync access token (OIDC) */
    getToken: () => Promise<string>;
    /** Function to get Storage capability token for a resource and actions */
    getStorageToken: (resource: string, actions: ("read" | "write")[]) => Promise<string>;
}
/** Change event types */
export type ChangeEventType = "local-upsert" | "local-delete" | "remote-upsert" | "remote-delete" | "ack" | "conflict";
/** Change event */
export interface ChangeEvent<T = unknown> {
    /** Type of change */
    type: ChangeEventType;
    /** Document (for upsert events) */
    doc?: T;
    /** Document ID (for delete events) */
    id?: string;
    /** Version number */
    version?: number;
    /** Vector clock for causality tracking */
    vectorClock?: Record<string, number>;
    /** Conflict data (for conflict events) */
    conflict?: {
        local: T;
        remote: T;
        base: T;
        resolve: (merged: T) => void;
    };
}
/** Sync state */
export interface SyncState {
    /** Current sync status */
    status: "connecting" | "synced" | "disconnected" | "error";
    /** Current version */
    version: number;
    /** Vector clock */
    vectorClock: Record<string, number>;
    /** Last error if any */
    error?: Error;
}
/** Sync options */
export interface SyncOptions {
    /** Sync direction */
    direction?: "bidirectional" | "push" | "pull";
    /** Conflict resolution strategy */
    conflictStrategy?: "local-wins" | "remote-wins" | "merge" | "manual";
}
/** Database handle interface */
export interface DatabaseHandle<T = unknown> {
    /** Execute SQL query */
    execute(sql: string, params?: unknown[]): Promise<QueryResult>;
    /** Observable stream of changes */
    readonly changes$: import("rxjs").Observable<ChangeEvent<T>>;
    /** Upsert a document */
    upsert(doc: T): Promise<void>;
    /** Delete a document by ID */
    delete(id: string): Promise<void>;
    /** Get current sync state */
    readonly state$: import("rxjs").Observable<SyncState>;
    /** Start sync */
    sync(options?: SyncOptions): Promise<void>;
    /** Close the database */
    close(): Promise<void>;
    /** Get the database ID */
    readonly id: string;
}
/** Query result */
export interface QueryResult {
    columns: string[];
    rows: unknown[][];
}
/** Main sync SDK interface */
export interface SyncSDK {
    /** SQL database sync */
    sql: {
        /** Open a database by ID */
        open(databaseId: string): Promise<DatabaseHandle>;
        /** Create a new database */
        create(name: string): Promise<DatabaseHandle>;
        /** List databases */
        list(): Promise<{
            id: string;
            name: string | null;
        }[]>;
    };
    /** Remote KV catalog access only. These methods do not synchronize content. */
    kv: {
        open: import("@ofsdk/storage-client").StorageClient["openKvStore"];
        create: import("@ofsdk/storage-client").StorageClient["createKvStore"];
        list: import("@ofsdk/storage-client").StorageClient["listKvStores"];
    };
    /** Remote filesystem catalog access only. */
    fs: {
        /** Rejects because filesystem replication is not supported. */
        open(fsId: string): Promise<never>;
        /** Rejects because filesystem replication is not supported. */
        create(name: string): Promise<never>;
        /** List remote filesystems. This does not replicate them. */
        list(): Promise<{
            id: string;
            name: string | null;
        }[]>;
    };
    /** Close all connections */
    close(): Promise<void>;
}
//# sourceMappingURL=core.d.ts.map