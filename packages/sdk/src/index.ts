import {
  OidcClient,
  type OidcClientConfig,
  OidcClientError,
  type OidcClientOptions,
  type RegistrationOptions,
  type SigninOptions,
} from "@ofsdk/oidc-client";
import type { Database, HistoryRecord } from "@ofsdk/sql";
import {
  type EnsureDatabaseRequest,
  type PutResourceGrantRequest,
  type ResourceKind,
  type SqlRequest,
  type StorageAction,
  StorageClient,
  type StorageConnection,
} from "@ofsdk/storage-client";
import { type SqlNamedSyncStatus, storageSqlPeer, watchSqlSync } from "./sql-sync.js";
import { ContextSocket } from "./storage.js";
import { type AttachFileSystemOptions, watchStorageFileSystem } from "./storage-fs-sync.js";

export type {
  PutResourceGrantRequest,
  ResourceGrantResponse,
} from "@ofsdk/storage-client";
export {
  ResourceGrantState,
  ResourceKind,
  ResourceMemberRole,
} from "@ofsdk/storage-client";
export {
  type FileSystemPeer,
  type FileSystemPeerOptions,
  type FileSystemSyncScope,
  type FileSystemSyncStatus,
  fileSystemPeer,
  watchFileSystemSync,
} from "./fs-sync.js";
export { PeerApprovals } from "./peer-approvals.js";
export type { PeerIdentity } from "./peer-identity.js";
export { hex } from "./peer-identity.js";
export {
  type PairingInvitation,
  type PairingState,
  PeerPairing,
  pairingFragment,
  parsePairingFragment,
} from "./peer-pairing.js";
export {
  type ApprovedPeer,
  type PeerPresenceOptions,
  watchApprovedPeers,
  watchPeerPresence,
} from "./peer-presence.js";
export {
  createRoomPhrase,
  deriveRoomId,
  normalizeRoomPhrase,
} from "./peer-room-id.js";
export {
  BrowserPeerStore,
  getBrowserPeerStore,
  type PeerStoreSettings,
} from "./peer-store.js";
export type { AttachFileSystemOptions } from "./storage-fs-sync.js";
export type { SqlNamedSyncStatus };
export type ApplicationSyncStatus = SqlNamedSyncStatus & Readonly<{ databaseName: string }>;

export type AttachSqlDatabaseOptions = {
  database: Database;
  /** Attach to this existing Storage Resource instead of using the local name as a creation key. */
  resourceId?: string;
  records?: readonly HistoryRecord[];
  validate?: (stage: Database) => Promise<unknown>;
};

export type StorageAccess = Readonly<
  Pick<
    StorageClient,
    | "listFileSystems"
    | "createFileSystem"
    | "ensureDatabase"
    | "createDatabase"
    | "listDatabases"
    | "getDatabase"
    | "deleteDatabase"
    | "executeSql"
    | "findSqlDatabaseByCreationKey"
    | "putResourceGrant"
    | "listResourceGrants"
    | "listOwnedResourceGrants"
    | "submitResourceGrantPublicKey"
    | "wrapResourceGrant"
    | "claimResourceGrant"
    | "revokeResourceGrant"
  > & {
    openSocket(filesystemId: string, signal?: AbortSignal): Promise<StorageConnection>;
  }
>;

export type SdkOptions = {
  idpBaseUrl: string;
  storageBaseUrl: string;
  client: Omit<OidcClientConfig, "authority" | "registration"> & {
    registration: OidcClientConfig["registration"] & {
      application: { uri: string; name?: string };
    };
  };
  fetch?: OidcClientOptions["fetch"];
  disableNativeRequests?: boolean;
  projectOwned?: boolean;
  oidcStorage?: OidcClientOptions["storage"];
  onSyncStatus?: (status: ApplicationSyncStatus) => void;
};
export type Identity = Readonly<{
  issuer: string;
  subject: string;
  application: string;
  clientId: string;
}>;
export type Session = Readonly<{
  status: "initializing" | "unauthenticated" | "authenticated" | "ended" | "disposed";
  identity?: Identity;
  generation: number;
  userEmail?: string;
}>;

export class ApplicationSdk {
  readonly #oidc: OidcClient;
  readonly #options: SdkOptions;
  readonly #fetch: SdkOptions["fetch"];
  #session: Session = Object.freeze({
    status: "initializing",
    generation: 0,
  });
  #listeners = new Set<(session: Session) => void>();
  #epoch = 0;
  #controller = new AbortController();
  #restore: Promise<void> | undefined;
  #callbackEpoch: number | undefined;
  #loginState: string | undefined;
  readonly #storageChanged = (event: StorageEvent) => {
    if (this.#oidc.isStoredTokenEvent(event)) this.#checkStoredLogin();
  };
  constructor(options: SdkOptions) {
    const { onSyncStatus, oidcStorage, ...configuration } = options;
    this.#options = {
      ...structuredClone({ ...configuration, fetch: undefined }),
      ...(onSyncStatus === undefined ? {} : { onSyncStatus }),
    };
    this.#fetch = options.fetch;
    if (!options.client.registration?.application?.uri?.trim())
      throw new Error("Application URI is required");
    StorageClient.validateServiceBase(options.storageBaseUrl);
    this.#oidc = new OidcClient({
      projectOwned: options.projectOwned ?? true,
      clientConfig: {
        ...this.#options.client,
        authority: options.idpBaseUrl,
      },
      storage: oidcStorage ?? "local",
      ...(options.fetch ? { fetch: options.fetch } : {}),
      disableNativeRequests: options.disableNativeRequests ?? false,
    });
    if (typeof window !== "undefined") window.addEventListener("storage", this.#storageChanged);
  }
  get session(): Session {
    return this.#session;
  }
  subscribe(listener: (session: Session) => void): () => void {
    if (this.#session.status === "disposed") return () => {};
    this.#listeners.add(listener);
    listener(this.#session);
    return () => {
      this.#listeners.delete(listener);
    };
  }
  #publish(
    status: Session["status"],
    identity?: Identity,
    userEmail?: string,
    beforeNotify?: () => void
  ) {
    this.#session = Object.freeze({
      status,
      identity,
      ...(userEmail !== undefined && { userEmail }),
      generation: this.#epoch,
    } as Session);
    try {
      beforeNotify?.();
    } finally {
      for (const listener of this.#listeners) listener(this.#session);
    }
  }
  #checkStoredLogin() {
    if (this.#session.status !== "authenticated") return;
    const stored = this.#oidc.getStoredTokenResponse();
    if (!stored || stored.state !== this.#loginState) this.#retire("ended");
  }
  #active(epoch = this.#epoch) {
    if (epoch === this.#epoch) this.#checkStoredLogin();
    if (
      epoch !== this.#epoch ||
      this.#session.status === "disposed" ||
      this.#session.status === "ended"
    )
      throw new Error("Authentication context has ended");
  }
  #terminal(error: unknown): boolean {
    if (error instanceof OidcClientError)
      return (
        [
          "NO_ACCESS_TOKEN",
          "NO_REFRESH_TOKEN",
          "INVALID_USERINFO_RESPONSE",
          "INVALID_CLIENT_METADATA",
        ].includes(error.code) || error.details?.status === 401
      );
    const response = (error as { response?: Response } | null)?.response;
    return response?.status === 401 || response?.status === 400;
  }
  async #identity(epoch: number, signal = this.#controller.signal) {
    this.#active(epoch);
    const loginState = this.#oidc.getStoredTokenResponse()?.state;
    try {
      const verified = await this.#oidc.getVerifiedIdentity(signal);
      signal.throwIfAborted();
      this.#active(epoch);
      const clientId = this.#oidc.registeredClientId;
      if (!clientId) throw new Error("Missing issued OAuth Client ID");
      const identity = Object.freeze({
        issuer: verified.issuer,
        subject: verified.subject,
        application: this.#options.client.registration.application.uri,
        clientId,
      });
      const old = this.#session.identity;
      if (
        old &&
        (old.subject !== identity.subject ||
          old.issuer !== identity.issuer ||
          old.clientId !== identity.clientId)
      ) {
        this.#end("ended");
        throw new Error("Identity changed; sign in again");
      }
      if (!old) {
        this.#loginState = verified.loginState;
        const { email } = verified.userInfo;
        this.#publish("authenticated", identity, typeof email === "string" ? email : undefined);
      }
      this.#active(epoch);
      return verified.accessToken;
    } catch (error) {
      if (epoch === this.#epoch && !signal.aborted) {
        this.#checkStoredLogin();
        if (epoch === this.#epoch) {
          if (this.#oidc.getStoredTokenResponse()?.state !== loginState) this.#retire("ended");
          else if (this.#terminal(error)) this.#end("ended");
        }
      }
      throw new Error("Unable to establish authenticated identity");
    }
  }
  async restore(): Promise<void> {
    this.#requireCleanup();
    this.#checkStoredLogin();
    if (this.#session.status === "ended" || this.#callbackEpoch === this.#epoch) return;
    this.#active();
    if (!this.#restore) {
      const epoch = this.#epoch;
      this.#restore = Promise.resolve()
        .then(async () => {
          if (epoch !== this.#epoch) return;
          if (!this.#oidc.getStoredTokenResponse()) {
            this.#publish("unauthenticated");
            return;
          }
          await this.#identity(epoch);
        })
        .catch((cause: unknown) => {
          if (epoch === this.#epoch || this.#session.status === "ended") throw cause;
        })
        .finally(() => {
          if (epoch === this.#epoch) this.#restore = undefined;
        });
    }
    return this.#restore;
  }
  async handleSigninCallback(url: URL): Promise<void> {
    this.#beginSignin();
    const epoch = this.#epoch + 1;
    this.#callbackEpoch = epoch;
    let completedState: string | undefined;
    try {
      this.#retire("initializing");
      this.#active(epoch);
      const response = await this.#oidc.handleSigninCallback(url);
      if (!response) throw new Error("Missing authorization code");
      completedState = response.state;
      if (this.#oidc.getStoredTokenResponse()?.state !== completedState)
        throw new Error("Login was replaced");
      this.#active(epoch);
      await this.#identity(epoch);
    } catch {
      if (epoch === this.#epoch && this.#session.status !== "authenticated") {
        const current = this.#oidc.getStoredTokenResponse()?.state;
        if (completedState !== undefined && current === completedState) {
          try {
            this.#oidc.clearStoredTokenResponse({ durable: true });
          } catch {
            this.#retire("ended");
            throw new Error(
              "Sign-in callback failed and credential cleanup is incomplete. Retry sign-out."
            );
          }
        }
        this.#publish("unauthenticated");
      }
      throw new Error("Sign-in callback could not be completed");
    } finally {
      if (this.#callbackEpoch === epoch) this.#callbackEpoch = undefined;
    }
  }
  async getAuthorizationUrl(options?: SigninOptions): Promise<URL> {
    this.#beginSignin();
    const epoch = this.#epoch;
    try {
      const url = await this.#oidc.getAuthorizationUrl(options);
      this.#active(epoch);
      return url;
    } catch {
      throw new Error("Unable to start sign-in");
    }
  }
  async signin(options?: SigninOptions): Promise<void> {
    this.#beginSignin();
    try {
      await this.#oidc.signin(options);
    } catch {
      throw new Error("Unable to start sign-in");
    }
  }
  async startRegistration(options?: RegistrationOptions): Promise<void> {
    this.#beginSignin();
    try {
      await this.#oidc.startRegistration(options);
    } catch {
      throw new Error("Unable to start registration");
    }
  }
  /**
   * Synchronize a persistent local database for the current login only.
   * Use a separate local database per Resource. The SDK does not persist this binding.
   */
  attachSqlDatabase({
    database,
    resourceId,
    records = [],
    validate = async () => {},
  }: AttachSqlDatabaseOptions): {
    detach(): Promise<void>;
    sync(): void;
  } {
    this.#active();
    const { identity } = this.#session;
    const loginState = this.#loginState;
    if (!identity || !loginState) throw new Error("Sign in before attaching a SQL database");
    const databaseName = database.storageName;
    if (!databaseName) throw new Error("Attach a persistent SQL database");
    const epoch = this.#epoch;
    const controller = new AbortController();
    const signal = AbortSignal.any([this.#controller.signal, controller.signal]);
    const requireActive = () => {
      signal.throwIfAborted();
      this.#active(epoch);
    };
    const checkActive = () => {
      try {
        requireActive();
        return true;
      } catch {
        return false;
      }
    };
    const report = (next: SqlNamedSyncStatus) => {
      if (checkActive()) this.#options.onSyncStatus?.({ ...next, databaseName });
    };
    const storage = this.#options.storageBaseUrl;
    const token = this.#tokenProvider();
    const client = new StorageClient({
      idpBaseUrl: this.#options.idpBaseUrl,
      storageBaseUrl: storage,
      clientId: identity.clientId,
      async bearerToken(attempt) {
        requireActive();
        const value = await token(attempt ? AbortSignal.any([signal, attempt]) : signal);
        requireActive();
        return value;
      },
      fetch: (input, init) => {
        requireActive();
        return (this.#fetch ?? fetch)(input, {
          ...init,
          credentials: "omit",
          redirect: "error",
        });
      },
    });
    const started = Promise.resolve()
      .then(() => {
        if (!checkActive()) return;
        const peer = storageSqlPeer(client, storage, databaseName, signal, checkActive, resourceId);
        return watchSqlSync(database, peer, {
          scope: JSON.stringify([identity.issuer, storage, identity.application, identity.subject]),
          login: JSON.stringify([identity.clientId, loginState]),
          records,
          validate,
          signal,
          onStatus: report,
        });
      })
      .catch((cause: unknown) => {
        const error =
          cause instanceof Error ? cause : new Error("Could not start SQL sync", { cause });
        report({ status: "error", error });
      });
    let closing: Promise<void> | undefined;
    return {
      sync() {
        void started.then((watch) => watch?.sync());
      },
      detach() {
        controller.abort();
        closing ??= started.then((watch) => watch?.close());
        return closing;
      },
    };
  }
  /**
   * Syncs the exact persistent root through Storage for the current verified login.
   * Call `sync()` after local writes. Await `detach()` before closing the File System.
   */
  attachFileSystem(options: AttachFileSystemOptions): {
    detach(): Promise<void>;
    sync(): void;
  } {
    this.#active();
    const { identity } = this.#session;
    if (!identity) throw new Error("Sign in before attaching a File System");
    const epoch = this.#epoch;
    const controller = new AbortController();
    const signal = AbortSignal.any([this.#controller.signal, controller.signal]);
    const requireActive = () => {
      signal.throwIfAborted();
      this.#active(epoch);
    };
    const token = this.#tokenProvider();
    const client = new StorageClient({
      idpBaseUrl: this.#options.idpBaseUrl,
      storageBaseUrl: this.#options.storageBaseUrl,
      clientId: identity.clientId,
      bearerToken: token,
      fetch: (input, init) => {
        requireActive();
        return (this.#fetch ?? fetch)(input, {
          ...init,
          credentials: "omit",
          redirect: "error",
        });
      },
    });
    const watch = watchStorageFileSystem(options, client, signal, requireActive);
    return {
      sync: watch.sync,
      detach() {
        controller.abort();
        return watch.finished();
      },
    };
  }

  storage(): StorageAccess {
    this.#active();
    if (this.#session.status !== "authenticated" || !this.#session.identity)
      throw new Error("Sign in before using Storage");
    const epoch = this.#epoch;
    const active = () => this.#active(epoch);
    const contextSignal = this.#controller.signal;
    const combined = (signal?: AbortSignal) =>
      signal ? AbortSignal.any([contextSignal, signal]) : contextSignal;
    const client = new StorageClient({
      idpBaseUrl: this.#options.idpBaseUrl,
      storageBaseUrl: this.#options.storageBaseUrl,
      clientId: this.#session.identity.clientId,
      bearerToken: this.#tokenProvider(),
      fetch: (input, init) => {
        active();
        return (this.#fetch ?? fetch)(input, init);
      },
    });
    async function result<T>(pending: () => Promise<T>): Promise<T> {
      active();
      try {
        const value = await pending();
        active();
        return value;
      } catch (error) {
        active();
        throw error;
      }
    }
    return Object.freeze({
      ensureDatabase: (request: EnsureDatabaseRequest, signal?: AbortSignal) =>
        result(() => client.ensureDatabase(request, combined(signal))),
      createDatabase: (name?: string, signal?: AbortSignal) =>
        result(() => client.createDatabase(name, combined(signal))),
      listDatabases: (signal?: AbortSignal) => result(() => client.listDatabases(combined(signal))),
      getDatabase: (id: string, signal?: AbortSignal) =>
        result(() => client.getDatabase(id, combined(signal))),
      deleteDatabase: (id: string, signal?: AbortSignal) =>
        result(() => client.deleteDatabase(id, combined(signal))),
      executeSql: (
        id: string,
        request: SqlRequest,
        actions: StorageAction[],
        signal?: AbortSignal
      ) => result(() => client.executeSql(id, request, actions, combined(signal))),
      listFileSystems: (signal?: AbortSignal) =>
        result(() => client.listFileSystems(combined(signal))),
      createFileSystem: (name?: string, signal?: AbortSignal) =>
        result(() => client.createFileSystem(name, combined(signal))),
      findSqlDatabaseByCreationKey: (creationKey: string, signal?: AbortSignal) =>
        result(() => client.findSqlDatabaseByCreationKey(creationKey, combined(signal))),
      putResourceGrant: (
        kind: ResourceKind,
        resourceId: string,
        request: PutResourceGrantRequest,
        signal?: AbortSignal
      ) => result(() => client.putResourceGrant(kind, resourceId, request, combined(signal))),
      listResourceGrants: (kind: ResourceKind, signal?: AbortSignal) =>
        result(() => client.listResourceGrants(kind, combined(signal))),
      listOwnedResourceGrants: (kind: ResourceKind, resourceId: string, signal?: AbortSignal) =>
        result(() => client.listOwnedResourceGrants(kind, resourceId, combined(signal))),
      submitResourceGrantPublicKey: (
        kind: ResourceKind,
        resourceId: string,
        publicKey: string,
        signal?: AbortSignal
      ) =>
        result(() =>
          client.submitResourceGrantPublicKey(kind, resourceId, publicKey, combined(signal))
        ),
      wrapResourceGrant: (
        kind: ResourceKind,
        resourceId: string,
        memberSubject: string,
        wrappedKey: string,
        signal?: AbortSignal
      ) =>
        result(() =>
          client.wrapResourceGrant(kind, resourceId, memberSubject, wrappedKey, combined(signal))
        ),
      claimResourceGrant: (kind: ResourceKind, resourceId: string, signal?: AbortSignal) =>
        result(() => client.claimResourceGrant(kind, resourceId, combined(signal))),
      revokeResourceGrant: (
        kind: ResourceKind,
        resourceId: string,
        memberSubject: string,
        signal?: AbortSignal
      ) =>
        result(() => client.revokeResourceGrant(kind, resourceId, memberSubject, combined(signal))),
      openSocket: async (id: string, signal?: AbortSignal) => {
        active();
        const opened = await client.openSocket(id, combined(signal)).catch((error) => {
          active();
          throw error;
        });
        try {
          active();
          signal?.throwIfAborted();
          return new ContextSocket(opened, active);
        } catch (error) {
          opened.close();
          throw error;
        }
      },
    });
  }
  #tokenProvider(): (signal?: AbortSignal) => Promise<string> {
    this.#active();
    if (this.#session.status !== "authenticated") throw new Error("Sign in before using Storage");
    const epoch = this.#epoch;
    const contextSignal = this.#controller.signal;
    return async (signal) => {
      this.#active(epoch);
      const token = await this.#identity(
        epoch,
        signal ? AbortSignal.any([signal, contextSignal]) : contextSignal
      );
      this.#active(epoch);
      return token;
    };
  }
  #requireCleanup() {
    if (this.#oidc.credentialCleanupPending) {
      if (this.#session.status !== "disposed" && this.#session.status !== "ended")
        this.#retire("ended");
      throw new Error("Sign-out is incomplete. Retry sign-out before signing in.");
    }
  }
  #beginSignin() {
    this.#requireCleanup();
    if (this.#session.status === "ended") this.#retire("unauthenticated");
    this.#active();
  }
  #retire(status: Session["status"], cleanup?: () => void) {
    ++this.#epoch;
    this.#restore = undefined;
    this.#loginState = undefined;
    const previous = this.#controller;
    this.#controller = new AbortController();
    this.#publish(status, undefined, undefined, () => {
      previous.abort();
      cleanup?.();
    });
  }
  #end(status: "ended" | "disposed") {
    this.#retire(status, () => {
      try {
        this.#oidc.clearStoredTokenResponse({ durable: true });
      } catch {
        throw new Error("Sign-out is incomplete. Check browser storage and retry sign-out.");
      }
    });
  }
  async signout(
    options: { provider?: boolean; redirectUri?: string } = {}
  ): Promise<{ providerLogout: "not-requested" | "initiated" | "failed" }> {
    if (this.#session.status === "disposed") return { providerLogout: "not-requested" };
    this.#end("ended");
    if (!options.provider) return { providerLogout: "not-requested" };
    try {
      await this.#oidc.signout({ redirectUri: options.redirectUri ?? "" });
      return { providerLogout: "initiated" };
    } catch {
      return { providerLogout: "failed" };
    }
  }
  dispose(): void {
    if (this.#session.status === "disposed") return;
    if (typeof window !== "undefined") window.removeEventListener("storage", this.#storageChanged);
    try {
      this.#checkStoredLogin();
      if (this.#session.status === "ended") this.#retire("disposed");
      else this.#end("disposed");
    } finally {
      this.#listeners.clear();
    }
  }
}

export { checkSignalingUrl, parseSignalingUrl } from "@ofsdk/signaling-client";
export {
  type BrowserApplicationSdkOptions,
  createBrowserApplicationSdk,
  NodeSetupRequiredError,
} from "./browser.js";
export {
  type DirectSyncPeerStatus,
  type DirectSyncScope,
  type DirectSyncSession,
  type DirectSyncSessionOptions,
  type DirectSyncStatus,
  startDirectSyncSession,
} from "./peer-session.js";
export {
  acceptPeerTransport,
  openPeerTransport,
  type PeerConnection,
  type PeerTransportOptions,
} from "./peer-transport.js";
