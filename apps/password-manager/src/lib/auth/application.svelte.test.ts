// @vitest-environment playwright

import type { ApplicationSdk, ApplicationSyncStatus, Session } from "@ofsdk/sdk";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import { userIdentityDatabaseName } from "$lib/user-identity";
import { PRIMARY_VAULT_DATABASE_NAME } from "$lib/vault/storage/vault-format";
import { clearStorage, secureNote } from "../../test/utils";
import { application } from "./application.svelte";

const sdkBoundary = vi.hoisted(() => ({ create: vi.fn() }));

// Mocking only the exports used at runtime: importOriginal deadlocks the
// browser module runner and the suite never finishes.
vi.mock("@ofsdk/sdk", () => ({
  createBrowserApplicationSdk: sdkBoundary.create,
  createRoomPhrase: vi.fn(),
  deriveRoomId: vi.fn(),
  getBrowserPeerStore: vi.fn(),
  startDirectSyncSession: vi.fn(),
  NodeSetupRequiredError: class NodeSetupRequiredError extends Error {},
}));
vi.mock("$app/navigation", () => ({ goto: vi.fn().mockResolvedValue(undefined) }));
vi.mock("$app/paths", () => ({ resolve: (path: string) => path }));
vi.mock("$env/dynamic/public", () => ({ env: {} }));

function createFakeSdk() {
  let current: Session = { status: "initializing", generation: 0 };
  const listeners = new Set<(session: Session) => void>();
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
      publish("ended");
    },
    attachSqlDatabase: vi.fn(() => {
      const attachment = { detach: vi.fn(() => detach()) };
      attachments.push(attachment);
      return attachment;
    }),
    setDetach(next: () => Promise<void>) {
      detach = next;
    },
    authenticate() {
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

beforeEach(async () => {
  await clearStorage();
});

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
    await vaultStateModule.createVault("synthetic-signout-password", "Retained local vault");
    const active = vaultStateModule.vaultData;
    if (!active) throw new Error("Expected the vault to be unlocked");
    await active.vault.encryptAndStore(secureNote("Retained local secret"));
    const identity = {
      id: active.vault.id,
      label: "Encrypted vault" as const,
      status: "ready" as const,
      databaseName: PRIMARY_VAULT_DATABASE_NAME,
    };

    await application.restore();
    expect(sdkBoundary.create).toHaveBeenCalledOnce();

    expect(sdk.subscribe).toHaveBeenCalledOnce();
    expect(sdk.restore).toHaveBeenCalledOnce();
    expect(application.isAuthenticated).toBe(true);
    await vi.waitFor(() => expect(sdk.attachSqlDatabase).toHaveBeenCalled());
    const identityDatabase = await userIdentityDatabaseName("local");
    expect(application.syncStatuses[identityDatabase]).toBeDefined();
    expect(application.syncStatuses[PRIMARY_VAULT_DATABASE_NAME]).toBeDefined();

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
    databaseName: PRIMARY_VAULT_DATABASE_NAME,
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
  const attach = sdk.attachSqlDatabase.getMockImplementation();
  if (!attach) throw new Error("Expected the attachment mock");
  if (!attach) throw new Error("Expected the attachment mock");
  sdk.attachSqlDatabase.mockImplementationOnce(() => {
    throw new Error("Attachment failed");
  });
  sdk.authenticate();
  await vi.waitFor(() => expect(application.syncStatus).toBe("error"));
  expect(application.isAuthenticated).toBe(true);
  sdk.attachSqlDatabase.mockImplementation(() => attach());

  await application.signout();

  expect(vaultStateModule.state.status).toBe("select-vault");
  expect(vaultStateModule.vaultData).toBeNull();
});

it("keeps authenticated synchronization active after the vault locks", async () => {
  await vaultStateModule.init();
  await vaultStateModule.createVault("synthetic-locked-sync-password", "Locked sync vault");
  await vaultStateModule.lockVault();
  sdk.authenticate();
  await vi.waitFor(() => expect(sdk.attachSqlDatabase).toHaveBeenCalled());

  expect(application.isAuthenticated).toBe(true);
  expect(vaultStateModule.state.status).toBe("select-vault");
  expect(sdk.attachments.every((attachment) => !attachment.detach.mock.calls.length)).toBe(true);
  if (!reportSyncStatus) throw new Error("Expected the SDK sync status callback");
  const identityDatabase = await userIdentityDatabaseName("local");
  reportSyncStatus({ status: "synced", databaseName: identityDatabase });
  reportSyncStatus({ status: "synced", databaseName: PRIMARY_VAULT_DATABASE_NAME });
  expect(application.syncStatus).toBe("synced");
  expect(application.syncStatuses[PRIMARY_VAULT_DATABASE_NAME]).toBe("synced");
  expect(application.syncStatuses[identityDatabase]).toBe("synced");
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
    databaseName: PRIMARY_VAULT_DATABASE_NAME,
  };
  await vaultStateModule.lockVault();

  sdk.authenticate();
  await vi.waitFor(() => expect(sdk.attachSqlDatabase).toHaveBeenCalledTimes(2));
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
    databaseName: PRIMARY_VAULT_DATABASE_NAME,
  };

  sdk.authenticate();
  await vi.waitFor(() => expect(sdk.attachSqlDatabase).toHaveBeenCalledTimes(2));
  let fail = true;
  sdk.setDetach(async () => {
    if (fail) {
      fail = false;
      throw new Error("Transient sync detach failure");
    }
  });

  await application.signout();

  expect(application.logoutError).toContain("Sign-out is incomplete");
  expect(sdk.attachments.map((attachment) => attachment.detach.mock.calls.length)).toEqual([1, 1]);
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
  // The identity release failed first, so only that attachment detaches again.
  expect(sdk.attachments.map((attachment) => attachment.detach.mock.calls.length)).toEqual([2, 1]);
  expect(application.logoutError).toBeNull();
  expect(vaultStateModule.vaultData).toBeNull();
  const unlockedAgain = await vaultStateModule.unlockExistingVault(password, identity);
  expect(unlockedAgain).toBeUndefined();
  expect(vaultStateModule.vaultData?.vault.name).toBe("Detach failure vault");
});
