import type { EnsureDatabaseRequest, PutResourceGrantRequest, ResourceDetail, ResourceGrantResponse, ResourceKind, ResourceListEntry, ResourceSummary, SqlRequest, SqlResponse } from "./generated/models/index.js";
export { ResourcesResidencyApi } from "./generated/apis/ResourcesResidencyApi.js";
export type { EnsureDatabaseRequest, PutResourceGrantRequest, ResourceDetail, ResourceGrantResponse, ResourceListEntry, ResourceSummary, SqlRequest, SqlResponse, SqlStatement, SqlValue, } from "./generated/models/index.js";
export { ResidencyMode } from "./generated/models/ResidencyMode.js";
export { ResourceGrantState } from "./generated/models/ResourceGrantState.js";
export { ResourceKind } from "./generated/models/ResourceKind.js";
export { ResourceMemberRole } from "./generated/models/ResourceMemberRole.js";
export type { ResourceResidency } from "./generated/models/ResourceResidency.js";
export { Configuration as StorageOwnerConfiguration } from "./generated/runtime.js";
export type StorageAction = "read" | "write";
export type FileSystemSyncTarget = {
    mode: "metadata";
    checkpoint?: string;
} | {
    mode: "upload" | "download";
    path: string;
};
export interface StorageFileSystemFrames {
    readonly failure?: Error;
    send(frame: Uint8Array): Promise<void>;
    receive(): Promise<Uint8Array>;
    canApply(): boolean;
    close(): void;
}
export declare class StorageOperationError extends Error {
    readonly status: number;
    constructor(status: number, message: string, options?: ErrorOptions);
}
export declare class DatabaseOperationError extends StorageOperationError {
    constructor(status: number);
}
export declare class StorageUnavailableError extends Error {
    constructor(message: string, options?: ErrorOptions);
}
export type StorageRequest = {
    type: "read";
    path: string;
} | {
    type: "write";
    path: string;
    content: number[];
} | {
    type: "append";
    path: string;
    content: number[];
} | {
    type: "delete";
    path: string;
} | {
    type: "entry";
    path: string;
} | {
    type: "list";
    path: string;
};
export type StorageEntry = {
    name: string;
    hash: string;
    size: number;
    local: boolean;
};
export type StorageResponse = {
    type: "authenticated";
} | {
    type: "read";
    content: number[];
} | {
    type: "written";
    entry: StorageEntry;
} | {
    type: "appended";
    entry: StorageEntry;
} | {
    type: "deleted";
} | {
    type: "entry";
    entry: StorageEntry;
} | {
    type: "listed";
    entries: StorageEntry[];
} | {
    type: "error";
    code: "invalidRequest" | "operationFailed" | "contentUnavailable";
};
type FetchFunction = (input: URL | RequestInfo, init?: RequestInit) => Promise<Response>;
export type StorageClientOptions = {
    idpBaseUrl: URL | string;
    storageBaseUrl: URL | string;
    clientId: string;
    bearerToken: (signal?: AbortSignal) => string | Promise<string>;
    fetch?: FetchFunction | undefined;
};
export type StorageConnection = Readonly<{
    socket: Pick<EventTarget, "addEventListener" | "removeEventListener">;
    request(request: StorageRequest): Promise<StorageResponse>;
    close(): void;
}>;
type StorageScope = Readonly<{
    signal: AbortSignal;
    requireActive(): void;
}>;
/** Resource operations for one session. Does not expose tokens or raw transports. */
export declare class ScopedStorage {
    #private;
    constructor(options: StorageClientOptions, scope?: StorageScope);
    listResourceGrants(kind: ResourceKind, signal?: AbortSignal): Promise<ResourceGrantResponse[]>;
    listOwnedResourceGrants(kind: ResourceKind, resourceId: string, signal?: AbortSignal): Promise<ResourceGrantResponse[]>;
    putResourceGrant(kind: ResourceKind, resourceId: string, putResourceGrantRequest: PutResourceGrantRequest, signal?: AbortSignal): Promise<void>;
    submitResourceGrantPublicKey(kind: ResourceKind, resourceId: string, publicKey: string, signal?: AbortSignal): Promise<void>;
    wrapResourceGrant(kind: ResourceKind, resourceId: string, memberSubject: string, wrappedKey: string, signal?: AbortSignal): Promise<void>;
    claimResourceGrant(kind: ResourceKind, resourceId: string, signal?: AbortSignal): Promise<void>;
    revokeResourceGrant(kind: ResourceKind, resourceId: string, memberSubject: string, signal?: AbortSignal): Promise<void>;
    findSqlDatabaseByCreationKey(creationKey: string, signal?: AbortSignal): Promise<ResourceSummary | undefined>;
    createKvStore(name?: string, signal?: AbortSignal): Promise<ResourceSummary>;
    /** Read KV catalog metadata without opening a content or sync session. */
    openKvStore(storeId: string, signal?: AbortSignal): Promise<ResourceDetail>;
    listKvStores(signal?: AbortSignal): Promise<ResourceListEntry[]>;
    deleteKvStore(storeId: string, signal?: AbortSignal): Promise<void>;
    ensureDatabase(request: EnsureDatabaseRequest, signal?: AbortSignal): Promise<ResourceSummary>;
    createDatabase(name?: string, signal?: AbortSignal): Promise<ResourceSummary>;
    listDatabases(signal?: AbortSignal): Promise<ResourceListEntry[]>;
    getDatabase(databaseId: string, signal?: AbortSignal): Promise<ResourceDetail>;
    deleteDatabase(databaseId: string, signal?: AbortSignal): Promise<void>;
    checkSqlChanges(databaseIds: string[], signal?: AbortSignal): Promise<Record<string, string>>;
    executeSql(databaseId: string, request: SqlRequest, actions: StorageAction[], signal?: AbortSignal): Promise<SqlResponse>;
    getFileSystemWatermark(filesystemId: string, signal?: AbortSignal): Promise<string>;
    listFileSystems(signal?: AbortSignal): Promise<ResourceListEntry[]>;
    createFileSystem(name?: string, signal?: AbortSignal): Promise<ResourceSummary>;
    ensureFileSystem(name: string, signal?: AbortSignal): Promise<ResourceSummary>;
    openSocket(filesystemId: string, signal?: AbortSignal): Promise<StorageConnection>;
}
/** Storage operations for callers that manage their own credentials and sync lifecycle. */
export declare class StorageClient extends ScopedStorage {
    #private;
    static validateServiceBase(value: URL | string): void;
    constructor(options: StorageClientOptions);
    openFileSystemSync(id: string, target: FileSystemSyncTarget, signal: AbortSignal): Promise<StorageFileSystemFrames>;
    /** Get a Storage capability token for a resource and actions */
    getStorageToken(resource: string, actions: ("read" | "write")[], signal?: AbortSignal): Promise<string>;
    /** For a single live SQL attachment. Never use this client across login sessions. */
    getRetainedSqlSyncToken(actions: StorageAction[], signal?: AbortSignal): Promise<string>;
}
//# sourceMappingURL=index.d.ts.map