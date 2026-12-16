import {
  DefaultApi as IdpApi,
  Configuration as IdpConfiguration,
  FetchError as IdpFetchError,
  ResponseError as IdpResponseError,
  SubjectTokenType,
} from "@ofsdk/idp-client";
import { fileSystemFrames } from "./file-system-frames.js";
import { DefaultApi as StorageApi } from "./generated/apis/DefaultApi.js";
import { ResourceGrantsApi } from "./generated/apis/ResourceGrantsApi.js";
import { ResourcesApi } from "./generated/apis/ResourcesApi.js";
import { ResourcesSqlApi } from "./generated/apis/ResourcesSqlApi.js";
import type {
  DatabaseDetailResponse,
  DatabaseResource,
  EnsureDatabaseRequest,
  PutResourceGrantRequest,
  ResourceGrantResponse,
  ResourceKind,
  ResourceListEntry,
  SqlRequest,
  SqlResponse,
} from "./generated/models/index.js";
import { Configuration, FetchError, querystring, ResponseError } from "./generated/runtime.js";

export { ResourcesResidencyApi } from "./generated/apis/ResourcesResidencyApi.js";
export type {
  DatabaseDetailResponse,
  DatabaseResource,
  EnsureDatabaseRequest,
  PutResourceGrantRequest,
  ResourceGrantResponse,
  ResourceListEntry,
  SqlRequest,
  SqlResponse,
  SqlStatement,
  SqlValue,
} from "./generated/models/index.js";
export { ResidencyMode } from "./generated/models/ResidencyMode.js";
export { ResourceGrantState } from "./generated/models/ResourceGrantState.js";
export { ResourceKind } from "./generated/models/ResourceKind.js";
export { ResourceMemberRole } from "./generated/models/ResourceMemberRole.js";
export type { ResourceResidency } from "./generated/models/ResourceResidency.js";
export { Configuration as StorageOwnerConfiguration } from "./generated/runtime.js";
export type StorageAction = "read" | "write";

const grantAudience = {
  sql: "storage:databases",
  kv: "storage:kv",
  filesystem: "storage:filesystems",
} satisfies Record<ResourceKind, string>;

export type FileSystemSyncTarget =
  | { mode: "metadata" }
  | { mode: "upload" | "download"; path: string };

export interface StorageFileSystemFrames {
  send(frame: Uint8Array): Promise<void>;
  receive(): Promise<Uint8Array>;
  canApply(): boolean;
  close(): void;
}

export class DatabaseOperationError extends Error {
  readonly status: number;
  constructor(status: number) {
    super(`Database operation failed: ${status}`);
    this.name = "DatabaseOperationError";
    this.status = status;
  }
}

function storageUnavailable(cause: Error): Error {
  return new Error(
    "Storage service is unavailable. Check the Node status and connection, then retry.",
    { cause }
  );
}

async function databaseResult<T>(pending: Promise<T>): Promise<T> {
  try {
    return await pending;
  } catch (error) {
    if (error instanceof ResponseError) throw new DatabaseOperationError(error.response.status);
    if (error instanceof FetchError) throw storageUnavailable(error);
    throw error;
  }
}

export type StorageRequest =
  | { type: "read"; path: string }
  | { type: "write"; path: string; content: number[] }
  | { type: "append"; path: string; content: number[] }
  | { type: "delete"; path: string }
  | { type: "entry"; path: string }
  | { type: "list"; path: string };

export type StorageEntry = {
  name: string;
  hash: string;
  size: number;
  local: boolean;
};

export type StorageResponse =
  | { type: "authenticated" }
  | { type: "read"; content: number[] }
  | { type: "written"; entry: StorageEntry }
  | { type: "appended"; entry: StorageEntry }
  | { type: "deleted" }
  | { type: "entry"; entry: StorageEntry }
  | { type: "listed"; entries: StorageEntry[] }
  | {
      type: "error";
      code: "invalidRequest" | "operationFailed" | "contentUnavailable";
    };

export type FileSystemResource = { id: string; name: string | null };

/** Filesystem handle for remote file operations, not local replication. */
export class FilesystemHandle {
  private readonly storageClient: StorageClient;
  private readonly filesystemId: string;

  constructor(
    storageClient: StorageClient,
    filesystemId: string,
    _storeIdentity: { storeId: string; replicaId: string }
  ) {
    this.storageClient = storageClient;
    this.filesystemId = filesystemId;
  }

  /** Open a WebSocket connection for file operations */
  async openSocket(signal?: AbortSignal): Promise<StorageSocket> {
    return this.storageClient.openSocket(this.filesystemId, signal);
  }

  /** Get the filesystem ID */
  get id(): string {
    return this.filesystemId;
  }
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

export class StorageSocket {
  #queue = Promise.resolve();

  readonly socket: WebSocket;
  constructor(socket: WebSocket) {
    this.socket = socket;
  }

  request(request: StorageRequest): Promise<StorageResponse> {
    const response = this.#queue.then(async () => {
      const next = receive(this.socket);
      this.socket.send(JSON.stringify(request));
      return next;
    });
    this.#queue = response.then(
      () => undefined,
      () => undefined
    );
    return response;
  }

  close(): void {
    this.socket.close();
  }
}

export class StorageClient {
  static validateServiceBase(value: URL | string): void {
    parseUrl(value);
  }

  private readonly options: StorageClientOptions;
  constructor(options: StorageClientOptions) {
    this.options = options;
  }

  async listResourceGrants(
    kind: ResourceKind,
    signal?: AbortSignal
  ): Promise<ResourceGrantResponse[]> {
    const api = await this.grants(kind, "read", signal);
    return databaseResult(api.listResourceGrants({ kind }, signal ? { signal } : undefined));
  }

  async listOwnedResourceGrants(
    kind: ResourceKind,
    resourceId: string,
    signal?: AbortSignal
  ): Promise<ResourceGrantResponse[]> {
    const api = await this.grants(kind, "read", signal);
    return databaseResult(
      api.listOwnedResourceGrants({ kind, resourceId }, signal ? { signal } : undefined)
    );
  }

  async putResourceGrant(
    kind: ResourceKind,
    resourceId: string,
    putResourceGrantRequest: PutResourceGrantRequest,
    signal?: AbortSignal
  ): Promise<void> {
    const api = await this.grants(kind, "write", signal);
    return databaseResult(
      api.putResourceGrant(
        { kind, resourceId, putResourceGrantRequest },
        signal ? { signal } : undefined
      )
    );
  }

  async submitResourceGrantPublicKey(
    kind: ResourceKind,
    resourceId: string,
    publicKey: string,
    signal?: AbortSignal
  ): Promise<void> {
    const api = await this.grants(kind, "write", signal);
    return databaseResult(
      api.submitResourceGrantPublicKey(
        {
          kind,
          resourceId,
          submitResourceGrantPublicKeyRequest: { publicKey },
        },
        signal ? { signal } : undefined
      )
    );
  }

  async wrapResourceGrant(
    kind: ResourceKind,
    resourceId: string,
    memberSubject: string,
    wrappedKey: string,
    signal?: AbortSignal
  ): Promise<void> {
    const api = await this.grants(kind, "write", signal);
    return databaseResult(
      api.wrapResourceGrant(
        {
          kind,
          resourceId,
          wrapResourceGrantRequest: { memberSubject, wrappedKey },
        },
        signal ? { signal } : undefined
      )
    );
  }

  async claimResourceGrant(
    kind: ResourceKind,
    resourceId: string,
    signal?: AbortSignal
  ): Promise<void> {
    const api = await this.grants(kind, "write", signal);
    return databaseResult(
      api.claimResourceGrant({ kind, resourceId }, signal ? { signal } : undefined)
    );
  }

  async revokeResourceGrant(
    kind: ResourceKind,
    resourceId: string,
    memberSubject: string,
    signal?: AbortSignal
  ): Promise<void> {
    const api = await this.grants(kind, "write", signal);
    return databaseResult(
      api.revokeResourceGrant({ kind, resourceId, memberSubject }, signal ? { signal } : undefined)
    );
  }

  async listSqlDatabases(signal?: AbortSignal): Promise<ResourceListEntry[]> {
    const token = await this.exchangeToken(["read"], signal, "storage:databases");
    signal?.throwIfAborted();
    return databaseResult(this.resources(token).listDatabases(signal ? { signal } : undefined));
  }

  async findSqlDatabaseByCreationKey(
    creationKey: string,
    signal?: AbortSignal
  ): Promise<DatabaseResource | undefined> {
    const token = await this.exchangeToken(["read"], signal, "storage:databases");
    signal?.throwIfAborted();
    try {
      return await databaseResult(
        this.resources(token).getDatabaseByCreationKey(
          { creationKey },
          signal ? { signal } : undefined
        )
      );
    } catch (error) {
      if (error instanceof DatabaseOperationError && error.status === 404) return undefined;
      throw error;
    }
  }

  async createKvStore(name?: string, signal?: AbortSignal): Promise<DatabaseResource> {
    const token = await this.exchangeToken(["write"], signal, "storage:kv");
    signal?.throwIfAborted();
    return databaseResult(
      this.resources(token).createKv(
        { createResourceRequest: { name: name ?? null } },
        signal ? { signal } : undefined
      )
    );
  }

  /** Read KV catalog metadata without opening a content or sync session. */
  async openKvStore(storeId: string, signal?: AbortSignal): Promise<DatabaseDetailResponse> {
    const token = await this.exchangeToken(["read"], signal, "storage:kv");
    signal?.throwIfAborted();
    return databaseResult(
      this.resources(token).getKv({ id: storeId }, signal ? { signal } : undefined)
    );
  }

  async listKvStores(signal?: AbortSignal): Promise<ResourceListEntry[]> {
    const token = await this.exchangeToken(["read"], signal, "storage:kv");
    signal?.throwIfAborted();
    return databaseResult(this.resources(token).listKv(signal ? { signal } : undefined));
  }

  async deleteKvStore(storeId: string, signal?: AbortSignal): Promise<void> {
    const token = await this.exchangeToken(["write"], signal, "storage:kv");
    signal?.throwIfAborted();
    return databaseResult(
      this.resources(token).deleteKv({ id: storeId }, signal ? { signal } : undefined)
    );
  }

  // Filesystem methods
  async createFilesystem(name?: string): Promise<FilesystemHandle> {
    const token = await this.exchangeToken(["write"], undefined);
    const resource = await this.resources(token).createFileSystem(
      { createResourceRequest: { name: name ?? null } },
      undefined
    );
    return new FilesystemHandle(this, resource.id, {
      storeId: resource.id,
      replicaId: crypto.randomUUID(),
    });
  }

  async openFilesystem(filesystemId: string): Promise<FilesystemHandle> {
    const token = await this.exchangeToken(["read"], undefined);
    const resource = await this.resources(token).getFileSystem({ filesystemId }, undefined);
    return new FilesystemHandle(this, resource.id, {
      storeId: resource.id,
      replicaId: crypto.randomUUID(),
    });
  }

  // Existing methods
  async ensureDatabase(
    request: EnsureDatabaseRequest,
    signal?: AbortSignal
  ): Promise<DatabaseResource> {
    const token = await this.exchangeToken(["write"], signal, "storage:databases");
    signal?.throwIfAborted();
    return databaseResult(
      this.resources(token).ensureDatabase(
        { ensureDatabaseRequest: request },
        signal ? { signal } : undefined
      )
    );
  }

  async createDatabase(name?: string, signal?: AbortSignal): Promise<DatabaseResource> {
    const token = await this.exchangeToken(["write"], signal, "storage:databases");
    signal?.throwIfAborted();
    return databaseResult(
      this.resources(token).createDatabase(
        { createResourceRequest: { name: name ?? null } },
        signal ? { signal } : undefined
      )
    );
  }

  async listDatabases(signal?: AbortSignal): Promise<ResourceListEntry[]> {
    const token = await this.exchangeToken(["read"], signal, "storage:databases");
    signal?.throwIfAborted();
    return databaseResult(this.resources(token).listDatabases(signal ? { signal } : undefined));
  }

  async getDatabase(databaseId: string, signal?: AbortSignal): Promise<DatabaseDetailResponse> {
    const token = await this.exchangeToken(["read"], signal, "storage:databases");
    signal?.throwIfAborted();
    return databaseResult(
      this.resources(token).getDatabase({ databaseId }, signal ? { signal } : undefined)
    );
  }

  async deleteDatabase(databaseId: string, signal?: AbortSignal): Promise<void> {
    const token = await this.exchangeToken(["write"], signal, "storage:databases");
    signal?.throwIfAborted();
    return databaseResult(
      this.resources(token).deleteDatabase({ databaseId }, signal ? { signal } : undefined)
    );
  }

  async executeSql(
    databaseId: string,
    request: SqlRequest,
    actions: StorageAction[],
    signal?: AbortSignal
  ): Promise<SqlResponse> {
    const token = await this.exchangeToken(actions, signal, "storage:databases");
    signal?.throwIfAborted();
    const api = new ResourcesSqlApi(this.configuration(token));
    return databaseResult(
      api.executeSql({ databaseId, sqlRequest: request }, signal ? { signal } : undefined)
    );
  }

  async listFileSystems(signal?: AbortSignal): Promise<(ResourceListEntry & FileSystemResource)[]> {
    const token = await this.exchangeToken(["read"], signal);
    signal?.throwIfAborted();
    return (
      await this.resources(token)
        .listFileSystems(signal ? { signal } : undefined)
        .catch((error) => {
          if (error instanceof ResponseError)
            throw new Error(`Filesystem list failed: ${error.response.status}`);
          throw error;
        })
    ).map((resource) => ({ ...resource, name: resource.name ?? null }));
  }

  async createFileSystem(name?: string, signal?: AbortSignal): Promise<FileSystemResource> {
    const token = await this.exchangeToken(["write"], signal);
    signal?.throwIfAborted();
    const resource = await this.resources(token)
      .createFileSystem(
        { createResourceRequest: { name: name ?? null } },
        signal ? { signal } : undefined
      )
      .catch((error) => {
        if (error instanceof ResponseError)
          throw new Error(`Filesystem creation failed: ${error.response.status}`);
        throw error;
      });
    return { id: resource.id, name: resource.name ?? null };
  }

  async ensureFileSystem(name: string, signal: AbortSignal): Promise<{ id: string; name: string }> {
    const token = await this.exchangeToken(["write"], signal);
    signal.throwIfAborted();
    const response = await (this.options.fetch ?? fetch)(
      parseUrl(this.options.storageBaseUrl, "/filesystems/by-name"),
      {
        method: "PUT",
        headers: {
          Authorization: `Bearer ${token}`,
          "Content-Type": "application/json",
        },
        body: JSON.stringify({ name }),
        credentials: "omit",
        redirect: "error",
        signal,
      }
    );
    if (!response.ok) throw new Error(`File System lookup failed: ${response.status}`);
    const resource: unknown = await response.json().catch(() => undefined);
    signal.throwIfAborted();
    if (
      !resource ||
      typeof resource !== "object" ||
      !("id" in resource) ||
      typeof resource.id !== "string" ||
      !resource.id ||
      !("name" in resource) ||
      resource.name !== name
    )
      throw new Error("Invalid named File System response");
    return { id: resource.id, name };
  }

  async openFileSystemSync(
    id: string,
    target: FileSystemSyncTarget,
    signal: AbortSignal
  ): Promise<StorageFileSystemFrames> {
    const url = parseUrl(
      this.options.storageBaseUrl,
      `/filesystems/${encodeURIComponent(id)}/sync`
    );
    const token = await this.exchangeToken(["read", "write"], signal);
    url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
    url.searchParams.set("access_token", token);
    url.searchParams.set("mode", target.mode);
    if (target.mode !== "metadata") url.searchParams.set("path", target.path);
    signal.throwIfAborted();
    const socket = new WebSocket(url.href);
    const frames = fileSystemFrames(socket, signal);
    try {
      await opened(socket, signal);
      signal.throwIfAborted();
      if (!frames.canApply()) throw new Error("Storage File System sync socket opening failed");
      return frames;
    } catch (error) {
      frames.close();
      throw error;
    }
  }

  async openSocket(filesystemId: string, signal?: AbortSignal): Promise<StorageSocket> {
    signal?.throwIfAborted();
    if (!filesystemId) {
      throw new Error("Select a filesystem before opening storage");
    }
    const url = parseUrl(this.options.storageBaseUrl);
    const token = await this.exchangeToken(["read", "write"], signal);
    url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
    const operation = await new StorageApi(new Configuration()).upgradeSocketRequestOpts({
      accessToken: token,
      filesystemId,
      upgrade: "websocket",
      connection: "Upgrade",
      secWebSocketKey: "",
      secWebSocketVersion: "13",
    });
    url.pathname = url.pathname.replace(/\/+$/, "") + operation.path;
    url.search = querystring(operation.query ?? {});
    signal?.throwIfAborted();
    const socket = new WebSocket(url.href);
    try {
      await opened(socket, signal);
    } catch (error) {
      socket.close();
      throw error;
    }
    return new StorageSocket(socket);
  }

  /** Get a Storage capability token for a resource and actions */
  async getStorageToken(
    resource: string,
    actions: ("read" | "write")[],
    signal?: AbortSignal
  ): Promise<string> {
    return this.exchangeToken(actions, signal, resource);
  }

  private async exchangeToken(
    actions: ("read" | "write")[],
    signal?: AbortSignal,
    resource = "storage:filesystems"
  ): Promise<string> {
    signal?.throwIfAborted();
    const subjectToken = await this.options.bearerToken(signal);
    signal?.throwIfAborted();
    if (!subjectToken) {
      throw new Error("Missing OIDC access token");
    }
    const api = new IdpApi(
      new IdpConfiguration({
        basePath: parseUrl(this.options.idpBaseUrl).href.replace(/\/$/, ""),
        fetchApi: this.options.fetch ?? fetch,
      })
    );
    const result = await api
      .token(
        {
          grantType: "urn:ietf:params:oauth:grant-type:token-exchange",
          subjectToken,
          subjectTokenType: SubjectTokenType.UrnIetfParamsOauthTokenTypeAccessToken,
          resource,
          clientId: this.options.clientId,
          authorizationDetails: JSON.stringify([{ type: "storage", actions }]),
        },
        signal ? { signal } : undefined
      )
      .catch((error: unknown) => {
        if (error instanceof IdpResponseError)
          throw new Error(`Storage token exchange failed: ${error.response.status}`);
        if (error instanceof IdpFetchError) throw storageUnavailable(error);
        throw error;
      });
    signal?.throwIfAborted();
    if (!result.accessToken) {
      throw new Error("Storage token exchange returned no access token");
    }
    return result.accessToken;
  }

  private async grants(
    kind: ResourceKind,
    action: StorageAction,
    signal?: AbortSignal
  ): Promise<ResourceGrantsApi> {
    const token = await this.exchangeToken([action], signal, grantAudience[kind]);
    signal?.throwIfAborted();
    return new ResourceGrantsApi(this.configuration(token));
  }

  private resources(token: string): ResourcesApi {
    return new ResourcesApi(this.configuration(token));
  }

  private configuration(token: string): Configuration {
    return new Configuration({
      basePath: parseUrl(this.options.storageBaseUrl).href.replace(/\/$/, ""),
      fetchApi: this.options.fetch ?? fetch,
      headers: { Authorization: `Bearer ${token}` },
    });
  }
}

function parseUrl(value: URL | string, path = ""): URL {
  const url = new URL(value);
  if (url.protocol !== "http:" && url.protocol !== "https:") {
    throw new Error("Service base URL must use HTTP or HTTPS");
  }
  if (url.username || url.password || url.search || url.hash) {
    throw new Error("Service base URL must not contain credentials, query or fragment");
  }
  url.pathname = url.pathname.replace(/\/+$/, "") + path;
  return url;
}

function opened(socket: WebSocket, signal?: AbortSignal): Promise<void> {
  if (socket.readyState === WebSocket.OPEN) {
    return Promise.resolve();
  }
  return new Promise((resolve, reject) => {
    const cleanup = () => {
      socket.removeEventListener("open", onOpen);
      socket.removeEventListener("error", onError);
      socket.removeEventListener("close", onError);
      signal?.removeEventListener("abort", onAbort);
    };
    const onAbort = () => {
      cleanup();
      reject(new Error("Storage socket opening cancelled"));
    };
    const onOpen = () => {
      cleanup();
      resolve();
    };
    const onError = () => {
      cleanup();
      reject(new Error("Storage socket opening failed"));
    };
    socket.addEventListener("open", onOpen, { once: true });
    socket.addEventListener("error", onError, { once: true });
    socket.addEventListener("close", onError, { once: true });
    signal?.addEventListener("abort", onAbort, { once: true });
  });
}

function receive(socket: WebSocket): Promise<StorageResponse> {
  if (socket.readyState !== WebSocket.OPEN) {
    return Promise.reject(new Error("Storage socket not open"));
  }
  return new Promise((resolve, reject) => {
    const cleanup = () => {
      socket.removeEventListener("message", onMessage);
      socket.removeEventListener("error", onError);
      socket.removeEventListener("close", onError);
      signal?.removeEventListener("abort", onAbort);
    };
    const onAbort = () => {
      cleanup();
      reject(new Error("Storage request cancelled"));
    };
    const onMessage = (event: MessageEvent) => {
      cleanup();
      try {
        const response = JSON.parse(event.data) as StorageResponse;
        resolve(response);
      } catch {
        reject(new Error("Invalid storage response"));
      }
    };
    const onError = () => {
      cleanup();
      reject(new Error("Storage socket error"));
    };
    socket.addEventListener("message", onMessage, { once: true });
    socket.addEventListener("error", onError, { once: true });
    socket.addEventListener("close", onError, { once: true });
    const signal = new AbortController().signal;
    signal.addEventListener("abort", onAbort, { once: true });
  });
}
