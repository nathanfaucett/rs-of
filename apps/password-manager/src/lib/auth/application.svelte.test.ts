// @vitest-environment playwright
import type {
  ApplicationSdk,
  ApplicationSyncStatus,
  AttachSqlDatabaseOptions,
  Session,
} from "@ofsdk/sdk";
import { Database } from "@ofsdk/sql";
import { afterEach, expect, it, vi } from "vitest";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import { clearStorage, secureNote } from "../../test/utils";
import { application } from "./application.svelte";

const sdkBoundary = vi.hoisted(() => ({ create: vi.fn() }));

vi.mock("@ofsdk/sdk", () => ({
  createBrowserApplicationSdk: sdkBoundary.create,
  NodeSetupRequiredError: class NodeSetupRequiredError extends Error {},
}));
vi.mock("$app/navigation", () => ({ goto: vi.fn().mockResolvedValue(undefined) }));
vi.mock("$app/paths", () => ({ resolve: (path: string) => path }));
vi.mock("$env/dynamic/public", () => ({ env: {} }));

function createFakeSdk() {
  let current: Session = { status: "initializing", generation: 0 };
  const listeners = new Set<(session: Session) => void>();
  let scope = "test-storage-scope";
  let detach: () => Promise<void> = async () => {};
  const attachments: { detach: ReturnType<typeof vi.fn> }[] = [];

  function publish(status: Session["status"]) {
    current = { status, generation: current.generation + 1 };
    for (const listener of listeners) listener(current);
  }

  const sdk = {
    get session() {
      return current;
    },
    subscribe: vi.fn((listener: (session: Session) => void) => {
      listeners.add(listener);
      listener(current);
      return () => listeners.delete(listener);
    }),
    restore: vi.fn(async () => {
      publish("authenticated");
    }),
    async signin() {},
    async signout() {
      scope = "test-storage-scope";
      publish("ended");
    },
    storageSyncScope: () => scope,
    attachSqlDatabase: vi.fn((_options: AttachSqlDatabaseOptions) => {
      const attachment = { detach: vi.fn(() => detach()) };
      attachments.push(attachment);
      return attachment;
    }),
    setDetach(next: () => Promise<void>) {
      detach = next;
    },
    authenticate(nextScope = "test-storage-scope") {
      scope = nextScope;
      publish("authenticated");
    },
    attachments,
  };

  return sdk;
}

const sdk = createFakeSdk();
let reportSyncStatus: ((status: ApplicationSyncStatus) => void) | undefined;
sdkBoundary.create.mockImplementation(
  (options: { onSyncStatus?: (status: ApplicationSyncStatus) => void }) => {
    reportSyncStatus = options.onSyncStatus;
    return Promise.resolve(sdk as unknown as ApplicationSdk);
  }
);

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

afterEach(async () => {
  await application.signout();
  await vaultStateModule.lockVault();
  vaultStateModule.dispose();
  await clearStorage();
  sdk.setDetach(async () => {});
  sdk.attachSqlDatabase.mockClear();
  sdk.attachments.length = 0;
});

it("waits for sync detach and vault lock before sign-out completes without deleting local data", async () => {
  const pendingDetach = deferred<void>();
  sdk.setDetach(() => pendingDetach.promise);
  try {
    await vaultStateModule.init();
    await application.restore();
    expect(sdkBoundary.create).toHaveBeenCalledOnce();

    expect(sdk.subscribe).toHaveBeenCalledOnce();
    expect(sdk.restore).toHaveBeenCalledOnce();
    expect(application.isAuthenticated).toBe(true);
    await vi.waitFor(() => expect(sdk.attachSqlDatabase).toHaveBeenCalledOnce());

    await vaultStateModule.createVault("synthetic-signout-password", "Retained local vault");
    const active = vaultStateModule.vaultData;
    if (!active) throw new Error("Expected the vault to be unlocked");
    await active.vault.encryptAndStore(secureNote("Retained local secret"));
    const identity = {
      id: active.vault.id,
      label: "Encrypted vault" as const,
      status: "ready" as const,
    };

    let completed = false;
    const signingOut = application.signout().then(() => {
      completed = true;
    });
    await vi.waitFor(() => expect(sdk.attachments[0]?.detach).toHaveBeenCalledOnce());

    expect(completed).toBe(false);
    expect(vaultStateModule.vaultData).toBeNull();

    pendingDetach.resolve(undefined);
    await signingOut;

    expect(vaultStateModule.state.status).toBe("select-vault");
    expect(vaultStateModule.vaultData).toBeNull();
    await vaultStateModule.unlockExistingVault("synthetic-signout-password", identity);
    const reopened = vaultStateModule.vaultData;
    if (!reopened) throw new Error("Expected the retained vault to unlock");
    const [secret] = await reopened.vault.loadSecrets();
    if (!secret) throw new Error("Expected the retained secret");
    await expect(reopened.vault.decryptSecret(secret)).resolves.toContain("Retained local secret");
  } finally {
    pendingDetach.resolve(undefined);
  }
});

it("locks a logged-out local vault when sign-out has no sync attachment", async () => {
  await vaultStateModule.init();
  await vaultStateModule.createVault("synthetic-local-password", "Local vault");
  const active = vaultStateModule.vaultData;
  if (!active) throw new Error("Expected the local vault to be unlocked");
  const identity = {
    id: active.vault.id,
    label: "Encrypted vault" as const,
    status: "ready" as const,
  };

  expect(application.isAuthenticated).toBe(false);
  expect(sdk.attachments).toHaveLength(0);
  await application.signout();

  expect(vaultStateModule.state.status).toBe("select-vault");
  expect(vaultStateModule.vaultData).toBeNull();
  await vaultStateModule.unlockExistingVault("synthetic-local-password", identity);
  expect(vaultStateModule.vaultData?.vault.name).toBe("Local vault");
});

it("locks the vault when the SDK cannot attach synchronization", async () => {
  await vaultStateModule.init();
  await vaultStateModule.createVault("synthetic-attach-password", "Failed attachment vault");
  sdk.attachSqlDatabase.mockImplementationOnce(() => {
    throw new Error("Attachment failed");
  });
  sdk.authenticate();
  await vi.waitFor(() => expect(application.syncStatus).toBe("error"));
  expect(application.isAuthenticated).toBe(true);

  await application.signout();

  expect(vaultStateModule.state.status).toBe("select-vault");
  expect(vaultStateModule.vaultData).toBeNull();
});

it("keeps authenticated synchronization active after the vault locks", async () => {
  await vaultStateModule.init();
  sdk.authenticate();
  await vi.waitFor(() => expect(sdk.attachSqlDatabase).toHaveBeenCalledOnce());
  await vaultStateModule.createVault("synthetic-locked-sync-password", "Locked sync vault");
  await vaultStateModule.lockVault();

  expect(application.isAuthenticated).toBe(true);
  expect(vaultStateModule.state.status).toBe("select-vault");
  expect(sdk.attachments[0]?.detach).not.toHaveBeenCalled();
  if (!reportSyncStatus) throw new Error("Expected the SDK sync status callback");
  reportSyncStatus({ status: "synced", databaseName: "password-manager" });
  expect(application.syncStatus).toBe("synced");
});

it("unlocks and reads a local vault while authenticated and offline without network requests", async () => {
  const password = "synthetic-authenticated-offline-password";
  await vaultStateModule.init();
  await vaultStateModule.createVault(password, "Authenticated offline vault");
  const active = vaultStateModule.vaultData;
  if (!active) throw new Error("Expected the new vault to be unlocked");
  await active.vault.encryptAndStore(secureNote("Authenticated offline secret"));
  const identity = {
    id: active.vault.id,
    label: "Encrypted vault" as const,
    status: "ready" as const,
  };
  await vaultStateModule.lockVault();

  sdk.authenticate();
  await vi.waitFor(() => expect(sdk.attachSqlDatabase).toHaveBeenCalledOnce());
  expect(application.isAuthenticated).toBe(true);

  const onlineDescriptor = Object.getOwnPropertyDescriptor(navigator, "onLine");
  Object.defineProperty(navigator, "onLine", { configurable: true, value: false });
  const fetchRequests = vi.fn((..._args: Parameters<typeof fetch>) =>
    Promise.reject(new TypeError("Network is offline"))
  );
  vi.stubGlobal("fetch", fetchRequests);
  try {
    expect(navigator.onLine).toBe(false);
    await vaultStateModule.unlockExistingVault(password, identity);
    expect(application.isAuthenticated).toBe(true);

    const reopened = vaultStateModule.vaultData;
    if (!reopened) throw new Error("Expected the local vault to unlock while offline");
    const [secret] = await reopened.vault.loadSecrets();
    if (!secret) throw new Error("Expected the encrypted local secret");
    await expect(reopened.vault.decryptSecret(secret)).resolves.toContain(
      "Authenticated offline secret"
    );
    expect(fetchRequests).not.toHaveBeenCalled();
  } finally {
    vi.unstubAllGlobals();
    if (onlineDescriptor) Object.defineProperty(navigator, "onLine", onlineDescriptor);
    else Reflect.deleteProperty(navigator, "onLine");
  }
});

it("retries a transient detach failure after locking and retaining local data", async () => {
  const password = "synthetic-detach-failure-password";
  await vaultStateModule.init();
  await vaultStateModule.createVault(password, "Detach failure vault");
  const active = vaultStateModule.vaultData;
  if (!active) throw new Error("Expected the new vault to be unlocked");
  await active.vault.encryptAndStore(secureNote("Retained after detach failure"));
  const identity = {
    id: active.vault.id,
    label: "Encrypted vault" as const,
    status: "ready" as const,
  };

  sdk.authenticate();
  await vi.waitFor(() => expect(sdk.attachSqlDatabase).toHaveBeenCalledOnce());
  let fail = true;
  sdk.setDetach(async () => {
    if (fail) {
      fail = false;
      throw new Error("Transient sync detach failure");
    }
  });

  await application.signout();

  expect(application.logoutError).toContain("Sign-out is incomplete");
  expect(sdk.attachments[0]?.detach).toHaveBeenCalledOnce();
  const options = sdk.attachSqlDatabase.mock.calls[0]?.[0];
  if (!options) throw new Error("Expected the SDK attachment options");
  expect(options.database.storageName).toBe("password-manager");
  // A failed detach is not proof that the worker stopped borrowing the database.
  options.database.client().close();
  expect(vaultStateModule.state.status).toBe("select-vault");
  expect(vaultStateModule.vaultData).toBeNull();
  await vaultStateModule.unlockExistingVault(password, identity);
  const reopened = vaultStateModule.vaultData;
  if (!reopened) throw new Error("Expected local data to remain unlockable");
  const [secret] = await reopened.vault.loadSecrets();
  if (!secret) throw new Error("Expected the retained local secret");
  await expect(reopened.vault.decryptSecret(secret)).resolves.toContain(
    "Retained after detach failure"
  );

  await application.signout();
  expect(sdk.attachments[0]?.detach).toHaveBeenCalledTimes(2);
  expect(() => options.database.client()).toThrow("SQL handle is closed");
  expect(application.logoutError).toBeNull();
  expect(vaultStateModule.vaultData).toBeNull();
  const unlockedAgain = await vaultStateModule.unlockExistingVault(password, identity);
  expect(unlockedAgain).toBeUndefined();
  expect(vaultStateModule.vaultData?.vault.name).toBe("Detach failure vault");
});

it("finishes detaching the old login before attaching the replacement", async () => {
  await vaultStateModule.init();
  await application.restore();
  if (!application.isAuthenticated) sdk.authenticate();
  await vi.waitFor(() => expect(sdk.attachSqlDatabase).toHaveBeenCalledOnce());
  const pendingDetach = deferred<void>();
  sdk.setDetach(() => pendingDetach.promise);
  try {
    sdk.authenticate();
    await vi.waitFor(() => expect(sdk.attachments[0]?.detach).toHaveBeenCalledOnce());
    await vi.waitFor(() => expect(application.syncStatus).toBe("connecting"));
    if (!reportSyncStatus) throw new Error("Expected the SDK sync status callback");
    reportSyncStatus({ status: "synced", databaseName: "password-manager" });
    expect(application.syncStatus).toBe("connecting");
    // Give an incorrectly started IndexedDB open time to reach the SDK boundary.
    await new Promise((resolve) => setTimeout(resolve, 200));
    expect(sdk.attachSqlDatabase).toHaveBeenCalledOnce();
  } finally {
    pendingDetach.resolve(undefined);
  }
  await vi.waitFor(() => expect(sdk.attachSqlDatabase).toHaveBeenCalledTimes(2));
});

it("waits for a vault close already in progress when signing out", async () => {
  await vaultStateModule.init();
  await application.restore();
  if (!application.isAuthenticated) sdk.authenticate();
  await vi.waitFor(() => expect(sdk.attachSqlDatabase).toHaveBeenCalledOnce());
  await vaultStateModule.createVault("synthetic-lock-race-password", "Closing vault");
  const active = vaultStateModule.vaultData;
  if (!active) throw new Error("Expected the vault to be unlocked");
  const pendingClose = deferred<void>();
  const close = active.vault.close.bind(active.vault);
  const closeSpy = vi.spyOn(active.vault, "close").mockImplementation(async () => {
    const closing = close();
    await pendingClose.promise;
    await closing;
  });
  const locking = vaultStateModule.lockVault();
  let signedOut = false;
  const signingOut = application.signout().then(() => {
    signedOut = true;
  });
  try {
    await vi.waitFor(() => expect(sdk.attachments[0]?.detach).toHaveBeenCalledOnce());
    await new Promise((resolve) => setTimeout(resolve, 200));
    expect(signedOut).toBe(false);
  } finally {
    pendingClose.resolve(undefined);
    await Promise.all([locking, signingOut]);
    closeSpy.mockRestore();
  }
  expect(vaultStateModule.state.status).toBe("select-vault");
});

it("does not attach a database whose open completes after sign-out starts", async () => {
  await vaultStateModule.init();
  const opening = deferred<void>();
  const pendingOpen = deferred<void>();
  const open = Database.open.bind(Database);
  const openSpy = vi.spyOn(Database, "open").mockImplementationOnce(async (...args) => {
    opening.resolve(undefined);
    await pendingOpen.promise;
    return open(...args);
  });
  let signingOut = Promise.resolve();
  try {
    await application.restore();
    if (!application.isAuthenticated) sdk.authenticate();
    await opening.promise;
    signingOut = application.signout();
    await vi.waitFor(() => expect(application.isAuthenticated).toBe(false));
    expect(application.syncStatus).toBe("idle");
  } finally {
    pendingOpen.resolve(undefined);
    await signingOut;
    openSpy.mockRestore();
  }
  expect(sdk.attachSqlDatabase).not.toHaveBeenCalled();
});

it("does not attach a database to a replacement Storage account", async () => {
  await vaultStateModule.init();
  await application.restore();
  if (!application.isAuthenticated) sdk.authenticate();
  await vi.waitFor(() => expect(sdk.attachSqlDatabase).toHaveBeenCalledOnce());
  await vaultStateModule.createVault("synthetic-local-password", "First account vault");
  sdk.authenticate("second-storage-account");
  await vi.waitFor(() => expect(application.syncError).toContain("different sync scope"));
  expect(sdk.attachSqlDatabase).toHaveBeenCalledOnce();
  const state = vaultStateModule.state;
  expect(state.status === "select-vault" && state.vaults).toHaveLength(1);
  sdk.authenticate();
  await vi.waitFor(() => expect(sdk.attachSqlDatabase).toHaveBeenCalledTimes(2));
});
