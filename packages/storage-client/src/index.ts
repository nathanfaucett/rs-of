import {
  DefaultApi as IdpApi,
  Configuration as IdpConfiguration,
  FetchError as IdpFetchError,
  ResponseError as IdpResponseError,
  SubjectTokenType,
} from "@ofsdk/idp-client";
import { ContextSocket } from "./context-socket.js";
import { fileSystemFrames } from "./file-system-frames.js";
import { DefaultApi as StorageApi } from "./generated/apis/DefaultApi.js";
import { ResourceGrantsApi } from "./generated/apis/ResourceGrantsApi.js";
import { ResourcesApi } from "./generated/apis/ResourcesApi.js";
import { ResourcesSqlApi } from "./generated/apis/ResourcesSqlApi.js";
import type {
  EnsureDatabaseRequest,
  PutResourceGrantRequest,
  ResourceDetail,
  ResourceGrantResponse,
  ResourceKind,
  ResourceListEntry,
  ResourceSummary,
  SqlRequest,
  SqlResponse,
} from "./generated/models/index.js";
import { Configuration, FetchError, querystring, ResponseError } from "./generated/runtime.js";

export { ResourcesResidencyApi } from "./generated/apis/ResourcesResidencyApi.js";
export type {
  EnsureDatabaseRequest,
  PutResourceGrantRequest,
  ResourceDetail,
  ResourceGrantResponse,
  ResourceListEntry,
  ResourceSummary,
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
  | { mode: "metadata"; checkpoint?: string }
  | { mode: "upload" | "download"; path: string };

export interface StorageFileSystemFrames {
  readonly failure?: Error;
  send(frame: Uint8Array): Promise<void>;
  receive(): Promise<Uint8Array>;
  canApply(): boolean;
  close(): void;
}

export class StorageOperationError extends Error {
  readonly status: number;
  constructor(status: number, message: string, options?: ErrorOptions) {
    super(message, options);
    this.name = "StorageOperationError";
    this.status = status;
  }
}

export class DatabaseOperationError extends StorageOperationError {
  constructor(status: number) {
    super(status, `Database operation failed: ${status}`);
    this.name = "DatabaseOperationError";
  }
}

export class StorageUnavailableError extends Error {
  constructor(message: string, options?: ErrorOptions) {
    super(message, options);
    this.name = "StorageUnavailableError";
  }
}

function storageUnavailable(cause: Error): Error {
  return new StorageUnavailableError(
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

class StorageSocket {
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

type StorageScope = Readonly<{ signal: AbortSignal; requireActive(): void }>;

/** Resource operations for one session. Does not expose tokens or raw transports. */
export class ScopedStorage {
  readonly #options: StorageClientOptions;
  readonly #scope: StorageScope | undefined;

  constructor(options: StorageClientOptions, scope?: StorageScope) {
    this.#scope = scope;
    this.#options = {
      ...options,
      fetch: (input, init) => {
        scope?.requireActive();
        init?.signal?.throwIfAborted();
        return (options.fetch ?? fetch)(input, init);
      },
    };
  }

  async #run<T>(
    caller: AbortSignal | undefined,
    operation: (signal: AbortSignal | undefined) => Promise<T>,
    discard?: (result: T) => void
  ): Promise<T> {
    const scope = this.#scope;
    if (!scope) return operation(caller);
    const signal = caller ? AbortSignal.any([scope.signal, caller]) : scope.signal;
    const active = () => {
      scope.requireActive();
      signal.throwIfAborted();
    };
    active();
    let result: T;
    try {
      result = await operation(signal);
    } catch (error) {
      scope.requireActive();
      throw error;
    }
    try {
      active();
    } catch (error) {
      discard?.(result);
      throw error;
    }
    return result;
  }

  listResourceGrants(kind: ResourceKind, signal?: AbortSignal): Promise<ResourceGrantResponse[]> {
    return this.#run(signal, async (signal) => {
      const api = await this.#grants(kind, "read", signal);
      return databaseResult(api.listResourceGrants({ kind }, signal ? { signal } : undefined));
    });
  }

  listOwnedResourceGrants(
    kind: ResourceKind,
    resourceId: string,
    signal?: AbortSignal
  ): Promise<ResourceGrantResponse[]> {
    return this.#run(signal, async (signal) => {
      const api = await this.#grants(kind, "read", signal);
      return databaseResult(
        api.listOwnedResourceGrants({ kind, resourceId }, signal ? { signal } : undefined)
      );
    });
  }

  putResourceGrant(
    kind: ResourceKind,
    resourceId: string,
    putResourceGrantRequest: PutResourceGrantRequest,
    signal?: AbortSignal
  ): Promise<void> {
    return this.#run(signal, async (signal) => {
      const api = await this.#grants(kind, "write", signal);
      return databaseResult(
        api.putResourceGrant(
          { kind, resourceId, putResourceGrantRequest },
          signal ? { signal } : undefined
        )
      );
    });
  }

  submitResourceGrantPublicKey(
    kind: ResourceKind,
    resourceId: string,
    publicKey: string,
    signal?: AbortSignal
  ): Promise<void> {
    return this.#run(signal, async (signal) => {
      const api = await this.#grants(kind, "write", signal);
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
    });
  }

  wrapResourceGrant(
    kind: ResourceKind,
    resourceId: string,
    memberSubject: string,
    wrappedKey: string,
    signal?: AbortSignal
  ): Promise<void> {
    return this.#run(signal, async (signal) => {
      const api = await this.#grants(kind, "write", signal);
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
    });
  }

  claimResourceGrant(kind: ResourceKind, resourceId: string, signal?: AbortSignal): Promise<void> {
    return this.#run(signal, async (signal) => {
      const api = await this.#grants(kind, "write", signal);
      return databaseResult(
        api.claimResourceGrant({ kind, resourceId }, signal ? { signal } : undefined)
      );
    });
  }

  revokeResourceGrant(
    kind: ResourceKind,
    resourceId: string,
    memberSubject: string,
    signal?: AbortSignal
  ): Promise<void> {
    return this.#run(signal, async (signal) => {
      const api = await this.#grants(kind, "write", signal);
      return databaseResult(
        api.revokeResourceGrant(
          { kind, resourceId, memberSubject },
          signal ? { signal } : undefined
        )
      );
    });
  }

  findSqlDatabaseByCreationKey(
    creationKey: string,
    signal?: AbortSignal
  ): Promise<ResourceSummary | undefined> {
    return this.#run(signal, async (signal) => {
      const token = await exchangeToken(this.#options, ["read"], signal, "storage:databases");
      signal?.throwIfAborted();
      try {
        return await databaseResult(
          this.#resources(token).getDatabaseByCreationKey(
            { creationKey },
            signal ? { signal } : undefined
          )
        );
      } catch (error) {
        if (error instanceof DatabaseOperationError && error.status === 404) return undefined;
        throw error;
      }
    });
  }

  createKvStore(name?: string, signal?: AbortSignal): Promise<ResourceSummary> {
    return this.#run(signal, async (signal) => {
      const token = await exchangeToken(this.#options, ["write"], signal, "storage:kv");
      signal?.throwIfAborted();
      return databaseResult(
        this.#resources(token).createKv(
          { createResourceRequest: { name: name ?? null } },
          signal ? { signal } : undefined
        )
      );
    });
  }

  /** Read KV catalog metadata without opening a content or sync session. */
  openKvStore(storeId: string, signal?: AbortSignal): Promise<ResourceDetail> {
    return this.#run(signal, async (signal) => {
      const token = await exchangeToken(this.#options, ["read"], signal, "storage:kv");
      signal?.throwIfAborted();
      return databaseResult(
        this.#resources(token).getKv({ id: storeId }, signal ? { signal } : undefined)
      );
    });
  }

  listKvStores(signal?: AbortSignal): Promise<ResourceListEntry[]> {
    return this.#run(signal, async (signal) => {
      const token = await exchangeToken(this.#options, ["read"], signal, "storage:kv");
      signal?.throwIfAborted();
      return databaseResult(this.#resources(token).listKv(signal ? { signal } : undefined));
    });
  }

  deleteKvStore(storeId: string, signal?: AbortSignal): Promise<void> {
    return this.#run(signal, async (signal) => {
      const token = await exchangeToken(this.#options, ["write"], signal, "storage:kv");
      signal?.throwIfAborted();
      return databaseResult(
        this.#resources(token).deleteKv({ id: storeId }, signal ? { signal } : undefined)
      );
    });
  }

  ensureDatabase(request: EnsureDatabaseRequest, signal?: AbortSignal): Promise<ResourceSummary> {
    return this.#run(signal, async (signal) => {
      const token = await exchangeToken(this.#options, ["write"], signal, "storage:databases");
      signal?.throwIfAborted();
      return databaseResult(
        this.#resources(token).ensureDatabase(
          { ensureDatabaseRequest: request },
          signal ? { signal } : undefined
        )
      );
    });
  }

  createDatabase(name?: string, signal?: AbortSignal): Promise<ResourceSummary> {
    return this.#run(signal, async (signal) => {
      const token = await exchangeToken(this.#options, ["write"], signal, "storage:databases");
      signal?.throwIfAborted();
      return databaseResult(
        this.#resources(token).createDatabase(
          { createResourceRequest: { name: name ?? null } },
          signal ? { signal } : undefined
        )
      );
    });
  }

  listDatabases(signal?: AbortSignal): Promise<ResourceListEntry[]> {
    return this.#run(signal, async (signal) => {
      const token = await exchangeToken(this.#options, ["read"], signal, "storage:databases");
      signal?.throwIfAborted();
      return databaseResult(this.#resources(token).listDatabases(signal ? { signal } : undefined));
    });
  }

  getDatabase(databaseId: string, signal?: AbortSignal): Promise<ResourceDetail> {
    return this.#run(signal, async (signal) => {
      const token = await exchangeToken(this.#options, ["read"], signal, "storage:databases");
      signal?.throwIfAborted();
      return databaseResult(
        this.#resources(token).getDatabase({ databaseId }, signal ? { signal } : undefined)
      );
    });
  }

  deleteDatabase(databaseId: string, signal?: AbortSignal): Promise<void> {
    return this.#run(signal, async (signal) => {
      const token = await exchangeToken(this.#options, ["write"], signal, "storage:databases");
      signal?.throwIfAborted();
      return databaseResult(
        this.#resources(token).deleteDatabase({ databaseId }, signal ? { signal } : undefined)
      );
    });
  }

  checkSqlChanges(databaseIds: string[], signal?: AbortSignal): Promise<Record<string, string>> {
    return this.#run(signal, async (signal) => {
      const token = await exchangeToken(this.#options, ["read"], signal, "storage:databases");
      signal?.throwIfAborted();
      const api = new ResourcesSqlApi(this.#configuration(token));
      const response = await databaseResult(
        api.checkSqlChanges({ sqlChangesRequest: { databaseIds } }, { signal })
      );
      return Object.fromEntries(
        response.watermarks.map(({ databaseId, watermark }) => [databaseId, watermark])
      );
    });
  }

  executeSql(
    databaseId: string,
    request: SqlRequest,
    actions: StorageAction[],
    signal?: AbortSignal
  ): Promise<SqlResponse> {
    return this.#run(signal, async (signal) => {
      const token = await exchangeToken(this.#options, actions, signal, "storage:databases");
      signal?.throwIfAborted();
      const api = new ResourcesSqlApi(this.#configuration(token));
      return databaseResult(
        api.executeSql({ databaseId, sqlRequest: request }, signal ? { signal } : undefined)
      );
    });
  }

  getFileSystemWatermark(filesystemId: string, signal?: AbortSignal): Promise<string> {
    return this.#run(signal, async (signal) => {
      const token = await exchangeToken(this.#options, ["read", "write"], signal);
      signal?.throwIfAborted();
      return databaseResult(
        this.#resources(token).getFileSystemWatermark(
          { filesystemId },
          { cache: "no-store", signal }
        )
      );
    });
  }

  listFileSystems(signal?: AbortSignal): Promise<ResourceListEntry[]> {
    return this.#run(signal, async (signal) => {
      const token = await exchangeToken(this.#options, ["read"], signal);
      signal?.throwIfAborted();
      return (
        await this.#resources(token)
          .listFileSystems(signal ? { signal } : undefined)
          .catch((error) => {
            if (error instanceof ResponseError)
              throw new Error(`Filesystem list failed: ${error.response.status}`);
            throw error;
          })
      ).map((resource) => ({ ...resource, name: resource.name ?? null }));
    });
  }

  createFileSystem(name?: string, signal?: AbortSignal): Promise<ResourceSummary> {
    return this.#run(signal, async (signal) => {
      const token = await exchangeToken(this.#options, ["write"], signal);
      signal?.throwIfAborted();
      const resource = await this.#resources(token)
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
    });
  }

  ensureFileSystem(name: string, signal?: AbortSignal): Promise<ResourceSummary> {
    return this.#run(signal, async (signal) => {
      const token = await exchangeToken(this.#options, ["write"], signal);
      signal?.throwIfAborted();
      const response = await this.#resources(token)
        .ensureFileSystemByNameRaw(
          { createResourceRequest: { name } },
          { credentials: "omit", redirect: "error", signal }
        )
        .catch((error) => {
          if (error instanceof ResponseError)
            throw new StorageOperationError(
              error.response.status,
              `File System lookup failed: ${error.response.status}`
            );
          if (error instanceof FetchError) throw storageUnavailable(error);
          throw error;
        });
      const resource = await response.value().catch(() => undefined);
      signal?.throwIfAborted();
      if (!resource || typeof resource.id !== "string" || !resource.id || resource.name !== name)
        throw new Error("Invalid named File System response");
      return { id: resource.id, name };
    });
  }

  openSocket(filesystemId: string, signal?: AbortSignal): Promise<StorageConnection> {
    return this.#run(
      signal,
      async (signal) => {
        signal?.throwIfAborted();
        if (!filesystemId) {
          throw new Error("Select a filesystem before opening storage");
        }
        const url = parseUrl(this.#options.storageBaseUrl);
        const token = await exchangeToken(this.#options, ["read", "write"], signal);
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
        return new ContextSocket(new StorageSocket(socket), () => this.#scope?.requireActive());
      },
      (connection) => connection.close()
    );
  }

  async #grants(
    kind: ResourceKind,
    action: StorageAction,
    signal?: AbortSignal
  ): Promise<ResourceGrantsApi> {
    const token = await exchangeToken(this.#options, [action], signal, grantAudience[kind]);
    signal?.throwIfAborted();
    return new ResourceGrantsApi(this.#configuration(token));
  }

  #resources(token: string): ResourcesApi {
    return new ResourcesApi(this.#configuration(token));
  }

  #configuration(token: string): Configuration {
    return new Configuration({
      basePath: parseUrl(this.#options.storageBaseUrl).href.replace(/\/$/, ""),
      fetchApi: this.#options.fetch ?? fetch,
      headers: { Authorization: `Bearer ${token}` },
    });
  }
}

/** Storage operations for callers that manage their own credentials and sync lifecycle. */
export class StorageClient extends ScopedStorage {
  static validateServiceBase(value: URL | string): void {
    parseUrl(value);
  }

  readonly #options: StorageClientOptions;
  readonly #fileSystemTokenRequests = new WeakMap<AbortSignal, Promise<string>>();
  readonly #sqlTokens = new Map<string, { token: string; expiresAt: number }>();

  constructor(options: StorageClientOptions) {
    super(options);
    this.#options = options;
  }

  async openFileSystemSync(
    id: string,
    target: FileSystemSyncTarget,
    signal: AbortSignal
  ): Promise<StorageFileSystemFrames> {
    const url = parseUrl(
      this.#options.storageBaseUrl,
      `/filesystems/${encodeURIComponent(id)}/sync`
    );
    // A batch shares cancellation and one in-flight exchange. The next batch
    // requests a fresh token, and Storage still authorizes each socket.
    let tokenRequest = this.#fileSystemTokenRequests.get(signal);
    if (!tokenRequest) {
      tokenRequest = exchangeToken(this.#options, ["read", "write"], signal).finally(() => {
        this.#fileSystemTokenRequests.delete(signal);
      });
      this.#fileSystemTokenRequests.set(signal, tokenRequest);
    }
    const token = await tokenRequest;
    url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
    url.searchParams.set("access_token", token);
    url.searchParams.set("mode", target.mode);
    if (target.mode === "metadata") {
      if (target.checkpoint) url.searchParams.set("checkpoint", target.checkpoint);
    } else {
      url.searchParams.set("path", target.path);
    }
    signal.throwIfAborted();
    const socket = new WebSocket(url.href);
    const frames = fileSystemFrames(socket, signal);
    try {
      await opened(socket, signal).catch((cause) => {
        signal.throwIfAborted();
        throw storageUnavailable(cause);
      });
      signal.throwIfAborted();
      return frames;
    } catch (error) {
      frames.close();
      throw error;
    }
  }

  /** Get a Storage capability token for a resource and actions */
  async getStorageToken(
    resource: string,
    actions: ("read" | "write")[],
    signal?: AbortSignal
  ): Promise<string> {
    return exchangeToken(this.#options, actions, signal, resource);
  }
  /** For a single live SQL attachment. Never use this client across login sessions. */
  async getRetainedSqlSyncToken(actions: StorageAction[], signal?: AbortSignal): Promise<string> {
    const scope = actions.join(" ");
    const started = Date.now();
    try {
      const { token, expiresIn } = await requestStorageToken(
        this.#options,
        actions,
        signal,
        "storage:sync"
      );
      if (expiresIn && Number.isFinite(expiresIn) && expiresIn > 0) {
        this.#sqlTokens.set(scope, { token, expiresAt: started + expiresIn * 1000 });
      } else {
        this.#sqlTokens.delete(scope);
      }
      return token;
    } catch (error) {
      signal?.throwIfAborted();
      const cause = error instanceof Error ? (error.cause ?? error) : error;
      if (
        cause instanceof IdpFetchError ||
        (cause instanceof IdpResponseError && [502, 504].includes(cause.response.status))
      ) {
        const retained = this.#sqlTokens.get(scope);
        if (retained && Date.now() < retained.expiresAt) return retained.token;
      }
      this.#sqlTokens.delete(scope);
      throw error;
    }
  }
}

async function exchangeToken(
  options: StorageClientOptions,
  actions: StorageAction[],
  signal?: AbortSignal,
  resource = "storage:filesystems"
): Promise<string> {
  return (await requestStorageToken(options, actions, signal, resource)).token;
}

async function requestStorageToken(
  options: StorageClientOptions,
  actions: ("read" | "write")[],
  signal: AbortSignal | undefined,
  resource: string
): Promise<{ token: string; expiresIn: number | null | undefined }> {
  signal?.throwIfAborted();
  const subjectToken = await options.bearerToken(signal);
  signal?.throwIfAborted();
  if (!subjectToken) {
    throw new Error("Missing OIDC access token");
  }
  const api = new IdpApi(
    new IdpConfiguration({
      basePath: parseUrl(options.idpBaseUrl).href.replace(/\/$/, ""),
      fetchApi: options.fetch ?? fetch,
    })
  );
  const result = await api
    .token(
      {
        grantType: "urn:ietf:params:oauth:grant-type:token-exchange",
        subjectToken,
        subjectTokenType: SubjectTokenType.UrnIetfParamsOauthTokenTypeAccessToken,
        resource,
        clientId: options.clientId,
        authorizationDetails: JSON.stringify([{ type: "storage", actions }]),
      },
      signal ? { signal } : undefined
    )
    .catch((error: unknown) => {
      if (error instanceof IdpResponseError)
        throw new StorageOperationError(
          error.response.status,
          `Storage token exchange failed: ${error.response.status}`,
          { cause: error }
        );
      if (error instanceof IdpFetchError) throw storageUnavailable(error);
      throw error;
    });
  signal?.throwIfAborted();
  if (!result.accessToken) {
    throw new Error("Storage token exchange returned no access token");
  }
  return { token: result.accessToken, expiresIn: result.expiresIn };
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
