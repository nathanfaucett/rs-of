import type { DatabaseDetailResponse, DatabaseResource, EnsureDatabaseRequest, PutResourceGrantRequest, ResourceGrantResponse, ResourceKind, ResourceListEntry, SqlRequest, SqlResponse } from "./generated/models/index.js";
export { ResourcesResidencyApi } from "./generated/apis/ResourcesResidencyApi.js";
export type { DatabaseDetailResponse, DatabaseResource, EnsureDatabaseRequest, PutResourceGrantRequest, ResourceGrantResponse, ResourceListEntry, SqlRequest, SqlResponse, SqlStatement, SqlValue, } from "./generated/models/index.js";
export { ResidencyMode } from "./generated/models/ResidencyMode.js";
export { ResourceGrantState } from "./generated/models/ResourceGrantState.js";
export { ResourceKind } from "./generated/models/ResourceKind.js";
export { ResourceMemberRole } from "./generated/models/ResourceMemberRole.js";
export type { ResourceResidency } from "./generated/models/ResourceResidency.js";
export { Configuration as StorageOwnerConfiguration } from "./generated/runtime.js";
export type StorageAction = "read" | "write";
export type FileSystemSyncTarget = {
    mode: "metadata";
} | {
    mode: "upload" | "download";
    path: string;
};
export interface StorageFileSystemFrames {
    send(frame: Uint8Array): Promise<void>;
    receive(): Promise<Uint8Array>;
    canApply(): boolean;
    close(): void;
}
export declare class DatabaseOperationError extends Error {
    readonly status: number;
    constructor(status: number);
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
export type FileSystemResource = {
    id: string;
    name: string | null;
};
/** Filesystem handle for remote file operations, not local replication. */
export declare class FilesystemHandle {
    private readonly storageClient;
    private readonly filesystemId;
    constructor(storageClient: StorageClient, filesystemId: string, _storeIdentity: {
        storeId: string;
        replicaId: string;
    });
    /** Open a WebSocket connection for file operations */
    openSocket(signal?: AbortSignal): Promise<StorageSocket>;
    /** Get the filesystem ID */
    get id(): string;
}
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
export declare class StorageSocket {
    #private;
    readonly socket: WebSocket;
    constructor(socket: WebSocket);
    request(request: StorageRequest): Promise<StorageResponse>;
    close(): void;
}
export declare class StorageClient {
    static validateServiceBase(value: URL | string): void;
    private readonly options;
    constructor(options: StorageClientOptions);
    listResourceGrants(kind: ResourceKind, signal?: AbortSignal): Promise<ResourceGrantResponse[]>;
    listOwnedResourceGrants(kind: ResourceKind, resourceId: string, signal?: AbortSignal): Promise<ResourceGrantResponse[]>;
    putResourceGrant(kind: ResourceKind, resourceId: string, putResourceGrantRequest: PutResourceGrantRequest, signal?: AbortSignal): Promise<void>;
    submitResourceGrantPublicKey(kind: ResourceKind, resourceId: string, publicKey: string, signal?: AbortSignal): Promise<void>;
    wrapResourceGrant(kind: ResourceKind, resourceId: string, memberSubject: string, wrappedKey: string, signal?: AbortSignal): Promise<void>;
    claimResourceGrant(kind: ResourceKind, resourceId: string, signal?: AbortSignal): Promise<void>;
    revokeResourceGrant(kind: ResourceKind, resourceId: string, memberSubject: string, signal?: AbortSignal): Promise<void>;
    listSqlDatabases(signal?: AbortSignal): Promise<ResourceListEntry[]>;
    findSqlDatabaseByCreationKey(creationKey: string, signal?: AbortSignal): Promise<DatabaseResource | undefined>;
    createKvStore(name?: string, signal?: AbortSignal): Promise<DatabaseResource>;
    /** Read KV catalog metadata without opening a content or sync session. */
    openKvStore(storeId: string, signal?: AbortSignal): Promise<DatabaseDetailResponse>;
    listKvStores(signal?: AbortSignal): Promise<ResourceListEntry[]>;
    deleteKvStore(storeId: string, signal?: AbortSignal): Promise<void>;
    createFilesystem(name?: string): Promise<FilesystemHandle>;
    openFilesystem(filesystemId: string): Promise<FilesystemHandle>;
    ensureDatabase(request: EnsureDatabaseRequest, signal?: AbortSignal): Promise<DatabaseResource>;
    createDatabase(name?: string, signal?: AbortSignal): Promise<DatabaseResource>;
    listDatabases(signal?: AbortSignal): Promise<ResourceListEntry[]>;
    getDatabase(databaseId: string, signal?: AbortSignal): Promise<DatabaseDetailResponse>;
    deleteDatabase(databaseId: string, signal?: AbortSignal): Promise<void>;
    executeSql(databaseId: string, request: SqlRequest, actions: StorageAction[], signal?: AbortSignal): Promise<SqlResponse>;
    listFileSystems(signal?: AbortSignal): Promise<(ResourceListEntry & FileSystemResource)[]>;
    createFileSystem(name?: string, signal?: AbortSignal): Promise<FileSystemResource>;
    ensureFileSystem(name: string, signal: AbortSignal): Promise<{
        id: string;
        name: string;
    }>;
    openFileSystemSync(id: string, target: FileSystemSyncTarget, signal: AbortSignal): Promise<StorageFileSystemFrames>;
    openSocket(filesystemId: string, signal?: AbortSignal): Promise<StorageSocket>;
    /** Get a Storage capability token for a resource and actions */
    getStorageToken(resource: string, actions: ("read" | "write")[], signal?: AbortSignal): Promise<string>;
    private exchangeToken;
    private grants;
    private resources;
    private configuration;
}
//# sourceMappingURL=index.d.ts.map