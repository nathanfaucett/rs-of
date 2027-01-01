import {
  OidcClient,
  type OidcClientConfig,
  OidcClientError,
  type OidcClientOptions,
  type RegistrationOptions,
  type SigninOptions,
} from "@ofsdk/oidc-client";
import type { Database, HistoryRecord } from "@ofsdk/sql";
import { ScopedStorage, StorageClient } from "@ofsdk/storage-client";
import { type SqlNamedSyncStatus, storageSqlPeer, watchSqlSync } from "./sql-sync.js";
import { StorageFreshness } from "./storage-freshness.js";
import {
  type AttachFileSystemOptions,
  assertFileSystemName,
  watchStorageFileSystem,
} from "./storage-fs-sync.js";

export type {
  PutResourceGrantRequest,
  ResourceGrantResponse,
  ScopedStorage,
} from "@ofsdk/storage-client";
export {
  ResourceGrantState,
  ResourceKind,
  ResourceMemberRole,
} from "@ofsdk/storage-client";
export { createOfflineApp, OfflineApp } from "./app.js";
export {
  type AcceptOptions,
  type BindRequest,
  DeviceSync,
  type DeviceSyncOptions,
  type DeviceSyncStatus,
  defaultSignalingUrl,
  defaultStunServers,
  type PairingOptions,
  parseStunServers,
  type RoomOptions,
  type StoreSyncStatus,
  type SyncedFileSystem,
  type SyncedSqlDatabase,
  type SyncedStores,
} from "./device-sync.js";
export {
  type FileSystemPeer,
  type FileSystemPeerOptions,
  type FileSystemSyncScope,
  type FileSystemSyncStatus,
  fileSystemPeer,
  watchFileSystemSync,
} from "./fs-sync.js";
export type { LocalSettings, LocalSettingsTransaction } from "./local-settings.js";
export { PeerApprovals } from "./peer-approvals.js";
export type { PeerIdentity } from "./peer-identity.js";
export { hex } from "./peer-identity.js";
export {
  type PairingInvitation,
  type PairingState,
  PeerPairing,
  pairingQuery,
  pairingQueryKey,
  parsePairingQuery,
} from "./peer-pairing.js";
export type { AppJson, PeerRoom } from "./peer-store.js";
export type { AttachFileSystemOptions } from "./storage-fs-sync.js";
export type { SqlNamedSyncStatus };
export type ApplicationSyncStatus = SqlNamedSyncStatus & Readonly<{ databaseName: string }>;

export type AttachSqlDatabaseOptions = {
  database: Database;
  /** Attach to this existing Storage Resource instead of using a creation key. */
  resourceId?: string;
  /** Storage creation key and label; defaults to `database.storageName`. */
  creationKey?: string;
  records?: readonly HistoryRecord[];
  /** Runs the application's migrations on a private copy of older remote history. */
  migrate?: (remote: Database) => Promise<unknown>;
  validate?: (stage: Database) => Promise<unknown>;
};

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
  userName?: string;
}>;

function nonEmptyString(value: unknown): string | undefined {
  if (typeof value !== "string") return undefined;
  const trimmed = value.trim();
  return trimmed ? trimmed : undefined;
}

/** The IdP did not confirm the current sign-in, for example because the device is offline. */
export class SignInUnconfirmedError extends Error {
  override name = "SignInUnconfirmedError";

  constructor(cause: unknown) {
    super("Unable to establish authenticated identity", { cause });
  }
}

export class ApplicationSdk {
  readonly #storageFreshness = new StorageFreshness();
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
  get storageBaseUrl(): string {
    return this.#options.storageBaseUrl;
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
    profile?: { userEmail?: string; userName?: string },
    beforeNotify?: () => void
  ) {
    this.#session = Object.freeze({
      status,
      identity,
      ...(profile?.userEmail !== undefined && { userEmail: profile.userEmail }),
      ...(profile?.userName !== undefined && { userName: profile.userName }),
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
        const { email, preferred_username, name } = verified.userInfo;
        this.#publish("authenticated", identity, {
          userEmail: nonEmptyString(email),
          userName: nonEmptyString(preferred_username) ?? nonEmptyString(name),
        });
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
      throw new SignInUnconfirmedError(error);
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
    creationKey,
    records = [],
    migrate,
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
    if (resourceId !== undefined && creationKey !== undefined)
      throw new Error("Specify either resourceId or creationKey, not both");
    if (
      creationKey !== undefined &&
      (typeof creationKey !== "string" ||
        !creationKey.trim() ||
        creationKey !== creationKey.trim() ||
        new TextEncoder().encode(creationKey).byteLength > 128)
    )
      throw new Error("SQL creation key must be a trimmed non-empty string of at most 128 bytes");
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
        const peer = storageSqlPeer(
          client,
          storage,
          creationKey ?? databaseName,
          signal,
          checkActive,
          resourceId
        );
        return watchSqlSync(database, peer, {
          // The replica remembers its destination by scope, so the scope names the Resource.
          scope: JSON.stringify([
            identity.issuer,
            storage,
            identity.application,
            identity.subject,
            resourceId ?? creationKey ?? databaseName,
          ]),
          login: JSON.stringify([identity.clientId, loginState]),
          records,
          ...(migrate && { migrate }),
          validate,
          signal,
          onStatus: report,
          freshness: this.#storageFreshness,
          storage: client,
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
   * The attachment wakes on local writes and checks for remote changes while visible.
   * Await `detach()` before closing the File System.
   */
  attachFileSystem(options: AttachFileSystemOptions): {
    /** Rechecks all current Content Revisions in the next round. */
    verify(): void;
    detach(): Promise<void>;
  } {
    this.#active();
    const { identity } = this.#session;
    if (!identity) throw new Error("Sign in before attaching a File System");
    assertFileSystemName(options.name);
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
    const watch = watchStorageFileSystem(
      options,
      client,
      signal,
      requireActive,
      this.#storageFreshness
    );
    return {
      verify: watch.verify,
      detach() {
        controller.abort();
        return watch.finished();
      },
    };
  }

  storage(): ScopedStorage {
    this.#active();
    if (this.#session.status !== "authenticated" || !this.#session.identity)
      throw new Error("Sign in to your server first");
    const epoch = this.#epoch;
    const signal = this.#controller.signal;
    const storage = new ScopedStorage(
      {
        idpBaseUrl: this.#options.idpBaseUrl,
        storageBaseUrl: this.#options.storageBaseUrl,
        clientId: this.#session.identity.clientId,
        bearerToken: (attempt) => this.#identity(epoch, attempt ?? signal),
        fetch: this.#fetch,
      },
      { signal, requireActive: () => this.#active(epoch) }
    );
    Object.freeze(storage);
    return storage;
  }
  #tokenProvider(): (signal?: AbortSignal) => Promise<string> {
    this.#active();
    if (this.#session.status !== "authenticated") throw new Error("Sign in to your server first");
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
  discoverNodeServices,
  NodeSetupRequiredError,
} from "./browser.js";
export { checkNodeHealth } from "./node-health.js";
export {
  type DirectSyncChannel,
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
  PeerUnreachableError,
} from "./peer-transport.js";
