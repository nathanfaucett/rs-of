// @vitest-environment playwright

import {
  type ApplicationSdk,
  type ApplicationSyncStatus,
  checkNodeHealth,
  createBrowserApplicationSdk,
  type ResourceMemberRole,
  type Session,
} from "@ofsdk/sdk";
import type { Database } from "@ofsdk/sql";
import { DatabaseOperationError } from "@ofsdk/storage-client";
import { SyncError } from "@ofsdk/storage-sync-client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import { openUserIdentity, userIdentityDatabaseName } from "$lib/user-identity";
import { fromBase64, toBase64 } from "$lib/vault/storage/crypto";
import {
  LOCAL_IDENTITY_SUBJECT,
  readSharedVaultBinding,
} from "$lib/vault/storage/local-shared-vaults";
import { readProtectedVaultKey } from "$lib/vault/storage/protected-vault-key";
import {
  dbParams,
  PRIMARY_VAULT_DATABASE_NAME,
  parseText,
  vaultMigrations,
} from "$lib/vault/storage/vault-format";
import { listVaults } from "$lib/vault/vault";
import { clearStorage, getStorageClient, secureNote } from "../../test/utils";
import { application } from "./application.svelte";

async function unlockTestVault(
  password: string,
  identity: Parameters<typeof vaultStateModule.selectVault>[0]
) {
  if (!vaultStateModule.profileUnlocked) await vaultStateModule.unlockProfile(password);
  await vaultStateModule.selectVault(identity);
}

vi.mock("@ofsdk/sdk", { spy: true });
vi.mock("$app/navigation", () => ({ goto: vi.fn().mockResolvedValue(undefined) }));
vi.mock("$env/dynamic/public", () => ({
  env: { PUBLIC_UNIFIED_ORIGIN: "http://127.0.0.1:9", PUBLIC_STUN_SERVERS: "none" },
}));

type AttachOptions = { database: Database; resourceId?: string };
type StoredGrant = {
  memberSubject: string;
  ownerSubject: string;
  resourceId: string;
  role: ResourceMemberRole;
  publicKey: string;
  wrappedKey: string;
  state: "pending" | "keyed" | "ready" | "claimed";
};

const RESOURCE_ID = "2f6d0b6a-6a3c-4f2f-8a1e-9c0b1d2e3f4a";
const OTHER_RESOURCE_ID = "7b1c9a52-0f0e-4d3b-9c61-5a4e3f2d1b0c";
const OWNER_SUBJECT = "owner@unified.localhost";
const MEMBER_SUBJECT = "member@unified.localhost";
const OWNER_IDENTITY = {
  issuer: "https://unified.localhost:1355",
  subject: OWNER_SUBJECT,
  application: "password-manager",
  clientId: "password-manager-client",
};

const OWNER_SCOPE = JSON.stringify([
  OWNER_IDENTITY.issuer,
  OWNER_IDENTITY.application,
  OWNER_IDENTITY.subject,
]);
const MEMBER_SCOPE = JSON.stringify([
  OWNER_IDENTITY.issuer,
  OWNER_IDENTITY.application,
  MEMBER_SUBJECT,
]);

/** The Storage grant routes, with the server's state machine, for the owner and the member side. */
function createFakeStorage() {
  const rows = new Map<string, StoredGrant>();
  const rowKey = (resourceId: string, memberSubject: string) =>
    JSON.stringify([resourceId, memberSubject]);
  const vaultNames = new Map<string, { name: string; createdAt: string }>();
  let caller = OWNER_SUBJECT;
  let ownsVault = false;
  const storage = {
    listDatabases: async () => [],
    ensureDatabase: async () => ({ id: RESOURCE_ID }),
    findSqlDatabaseByCreationKey: vi.fn(async (creationKey: string) =>
      ownsVault && creationKey === PRIMARY_VAULT_DATABASE_NAME
        ? { id: RESOURCE_ID, creationKey, name: creationKey }
        : undefined
    ),
    putResourceGrant: vi.fn(
      async (
        _kind: string,
        resourceId: string,
        request: { memberSubject: string; role: ResourceMemberRole }
      ) => {
        if (request.memberSubject === OWNER_SUBJECT) throw new Error("400 Bad Request");
        rows.set(rowKey(resourceId, request.memberSubject), {
          memberSubject: request.memberSubject,
          ownerSubject: OWNER_SUBJECT,
          resourceId,
          role: request.role,
          publicKey: "",
          wrappedKey: "",
          state: "pending",
        });
      }
    ),
    listOwnedResourceGrants: vi.fn(async (_kind: string, resourceId: string) =>
      [...rows.values()].filter((row) => row.resourceId === resourceId).map((row) => ({ ...row }))
    ),
    listResourceGrants: vi.fn(async () => [...rows.values()].map((row) => ({ ...row }))),
    executeSql: vi.fn(async () => ({ results: [] })),
    markOwnedVaultAttached() {
      ownsVault = true;
    },
    async restoreSharedVault(database: Database) {
      const { storageName } = database;
      if (!storageName) throw new Error("Expected a named shared replica");
      const binding = await readSharedVaultBinding(storageName);
      const grant = binding && memberRow(binding.resourceId);
      if (grant?.state !== "claimed") throw new Error("The grant was not claimed");
      const metadata = binding && vaultNames.get(binding.vaultId);
      if (!metadata || !binding) throw new Error("No remote vault snapshot");
      const { vaultId: id } = binding;
      const { name, createdAt } = metadata;
      if (!(await database.initialRestoreIsEligible()))
        throw new Error("The vault already has history");
      const client = database.client();
      try {
        const tx = await client.transaction();
        await tx.migrate(vaultMigrations);
        await tx.executeRaw(
          "INSERT INTO vaults (id, name, created_at) VALUES (?, ?, ?)",
          dbParams(id, name, createdAt)
        );
        await tx.executeRaw(
          "INSERT INTO protected_vault_keys (vault_id, ciphertext) VALUES (?, ?)",
          dbParams(id, grant.wrappedKey)
        );
        await tx.commit();
      } finally {
        client.close();
      }
    },
    submitResourceGrantPublicKey: vi.fn(
      async (_kind: string, resourceId: string, publicKey: string) => {
        const row = memberRow(resourceId);
        if (!row) throw new Error("404 Not Found");
        if (row.state !== "pending" && row.state !== "keyed") throw new Error("409 Conflict");
        row.publicKey = publicKey;
        row.state = "keyed";
      }
    ),
    claimResourceGrant: vi.fn(async (_kind: string, resourceId: string) => {
      const row = memberRow(resourceId);
      if (!row) throw new Error("404 Not Found");
      if (row.state !== "ready") throw new Error("409 Conflict");
      row.state = "claimed";
    }),
    wrapResourceGrant: vi.fn(
      async (_kind: string, resourceId: string, memberSubject: string, wrappedKey: string) => {
        const row = rows.get(rowKey(resourceId, memberSubject));
        if (!row) throw new Error("404 Not Found");
        if (row.state !== "keyed" && row.state !== "ready") throw new Error("409 Conflict");
        row.wrappedKey = wrappedKey;
        row.state = "ready";
      }
    ),
    revokeResourceGrant: vi.fn(async (_kind: string, resourceId: string, memberSubject: string) => {
      rows.delete(rowKey(resourceId, memberSubject));
    }),
    /** The grant the token subject addresses, as the server resolves it. */
    signInAs(memberSubject: string) {
      caller = memberSubject;
    },
    publishVaultName(vaultId: string, name: string, createdAt: string) {
      vaultNames.set(vaultId, { name, createdAt });
    },
    /** The member side of the flow: ticket 07 owns it. */
    submitMemberPublicKey(memberSubject: string, publicKey: string) {
      const row = rows.get(rowKey(RESOURCE_ID, memberSubject));
      if (!row) throw new Error("404 Not Found");
      if (row.state !== "pending" && row.state !== "keyed") throw new Error("409 Conflict");
      row.publicKey = publicKey;
      row.state = "keyed";
    },
    claimGrant(memberSubject: string) {
      const row = rows.get(rowKey(RESOURCE_ID, memberSubject));
      if (row?.state !== "ready") throw new Error("409 Conflict");
      row.state = "claimed";
    },
    grants() {
      return [...rows.values()].map((row) => ({ ...row }));
    },
    reset() {
      rows.clear();
      for (const mock of [
        storage.findSqlDatabaseByCreationKey,
        storage.putResourceGrant,
        storage.listOwnedResourceGrants,
        storage.listResourceGrants,
        storage.executeSql,
        storage.submitResourceGrantPublicKey,
        storage.wrapResourceGrant,
        storage.claimResourceGrant,
        storage.revokeResourceGrant,
      ])
        mock.mockClear();
      vaultNames.clear();
      caller = OWNER_SUBJECT;
      ownsVault = false;
    },
  };

  function memberRow(resourceId: string): StoredGrant | undefined {
    return [...rows.values()].find(
      (row) => row.resourceId === resourceId && row.memberSubject === caller
    );
  }

  return storage;
}

function createFakeSdk(storage: ReturnType<typeof createFakeStorage>) {
  let current: Session = { status: "initializing", generation: 0, identity: OWNER_IDENTITY };
  const listeners = new Set<(session: Session) => void>();
  let detach: () => Promise<void> = async () => {};
  const attachments: { detach: ReturnType<typeof vi.fn> }[] = [];

  function publish(status: Session["status"], subject = OWNER_SUBJECT) {
    current = {
      status,
      generation: current.generation + 1,
      identity: { ...OWNER_IDENTITY, subject },
    };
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
    attachSqlDatabase: vi.fn(({ database, resourceId }: AttachOptions) => {
      const databaseName = database.storageName;
      if (databaseName === PRIMARY_VAULT_DATABASE_NAME && !resourceId)
        storage.markOwnedVaultAttached();
      if (resourceId && databaseName) {
        void storage.restoreSharedVault(database).then(
          () => reportSyncStatus?.({ databaseName, status: "synced" }),
          (error: Error) => reportSyncStatus?.({ databaseName, status: "error", error })
        );
      }
      const attachment = { detach: vi.fn(() => detach()), sync: vi.fn() };
      attachments.push(attachment);
      return attachment;
    }),
    setDetach(next: () => Promise<void>) {
      detach = next;
    },
    authenticate(subject = OWNER_SUBJECT) {
      publish("authenticated", subject);
    },
    attachFileSystem: vi.fn(),
    storage: () => storage,
    attachments,
  };

  return sdk;
}

const storage = createFakeStorage();
const sdk = createFakeSdk(storage);
let reportSyncStatus: ((status: ApplicationSyncStatus) => void) | undefined;
vi.mocked(checkNodeHealth).mockResolvedValue(undefined);
vi.mocked(createBrowserApplicationSdk).mockImplementation(async (options) => {
  reportSyncStatus = options.onSyncStatus;
  return sdk as unknown as ApplicationSdk;
});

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
  storage.reset();
  sdk.setDetach(async () => {});
  sdk.attachSqlDatabase.mockClear();
  sdk.attachments.length = 0;
});

async function createMemberIdentity() {
  const pair = await crypto.subtle.generateKey(
    {
      name: "RSA-OAEP",
      hash: "SHA-256",
      modulusLength: 2048,
      publicExponent: new Uint8Array([1, 0, 1]),
    },
    true,
    ["encrypt", "decrypt"]
  );
  return {
    privateKey: pair.privateKey,
    publicKey: toBase64(await crypto.subtle.exportKey("spki", pair.publicKey)),
  };
}

function dispatchWake(event: "focus" | "pageshow" | "online") {
  globalThis.dispatchEvent(new Event(event));
}

function dispatchVisibility() {
  Object.defineProperty(document, "visibilityState", { configurable: true, value: "visible" });
  document.dispatchEvent(new Event("visibilitychange"));
  Reflect.deleteProperty(document, "visibilityState");
}

/** The owner's own protected vault key row, read as an independent source of truth. */
async function readOwnerVaultKey(password: string, vaultId: string) {
  const identity = await openUserIdentity(LOCAL_IDENTITY_SUBJECT, password, false);
  const opened = await getStorageClient(PRIMARY_VAULT_DATABASE_NAME);
  try {
    const [vault] = await opened.client.execute(
      "SELECT created_at FROM vaults WHERE id = ?",
      (row) => parseText(row, "created_at"),
      dbParams(vaultId)
    );
    const [row] = await opened.client.execute(
      "SELECT ciphertext FROM protected_vault_keys WHERE vault_id = ?",
      (row) => parseText(row, "ciphertext"),
      dbParams(vaultId)
    );
    if (!vault || !row) throw new Error("Expected the vault and its protected key row");
    const key = await readProtectedVaultKey(
      { id: vaultId, createdAt: vault },
      identity.privateKey,
      row
    );
    if (!key) throw new Error("Expected the owner's vault key");
    return { key, createdAt: vault };
  } finally {
    opened.close();
  }
}

async function startSharedVault(password: string) {
  await vaultStateModule.init();
  await vaultStateModule.setupMasterPassword(password);
  await vaultStateModule.createVault("Shared vault");
  const active = vaultStateModule.vaultData;
  if (!active) throw new Error("Expected the vault to be unlocked");
  await active.vault.encryptAndStore(secureNote("Shared secret"));
  sdk.authenticate();
  await linkTestVault(password, active.vault.id);
  const linked = vaultStateModule.vaultData;
  if (!linked) throw new Error("Expected the linked vault to be unlocked");
  return linked.vault;
}

async function linkTestVault(password: string, vaultId: string) {
  await vi.waitFor(() => expect(application.accountRestore).toBe("ready"));
  const identity = (await listVaults()).find(({ id }) => id === vaultId);
  if (!identity) throw new Error("Expected a local vault to link");
  await unlockTestVault(password, identity);
  await application.linkLocalVault();
  await vi.waitFor(() => expect(sdk.attachSqlDatabase).toHaveBeenCalledTimes(2));
  return { ...identity, subject: OWNER_SCOPE };
}

it("waits for sync detach and vault lock before sign-out completes without deleting local data", async () => {
  const pendingDetach = deferred<void>();
  sdk.setDetach(() => pendingDetach.promise);
  try {
    await vaultStateModule.init();
    await vaultStateModule.setupMasterPassword("synthetic-signout-password");
    await vaultStateModule.createVault("Retained local vault");
    const active = vaultStateModule.vaultData;
    if (!active) throw new Error("Expected the vault to be unlocked");
    await active.vault.encryptAndStore(secureNote("Retained local secret"));
    await application.restore();
    expect(vi.mocked(createBrowserApplicationSdk)).toHaveBeenCalledOnce();

    expect(sdk.subscribe).toHaveBeenCalledOnce();
    expect(sdk.restore).toHaveBeenCalledOnce();
    expect(application.isAuthenticated).toBe(true);
    const identity = await linkTestVault("synthetic-signout-password", active.vault.id);
    const identityDatabase = await userIdentityDatabaseName(OWNER_SCOPE);
    expect(application.syncStatuses[identityDatabase]).toBeDefined();
    expect(application.syncStatuses[PRIMARY_VAULT_DATABASE_NAME]).toBeDefined();

    let completed = false;
    const signingOut = application.signout().then(() => {
      completed = true;
    });
    await vi.waitFor(
      () => expect(sdk.attachments.some(({ detach }) => detach.mock.calls.length === 1)).toBe(true),
      { timeout: 30_000 }
    );

    expect(completed).toBe(false);
    expect(vaultStateModule.vaultData).toBeNull();

    pendingDetach.resolve(undefined);
    await signingOut;

    expect(vaultStateModule.state.status).toBe("locked");
    expect(vaultStateModule.vaultData).toBeNull();
    await unlockTestVault("synthetic-signout-password", identity);
    const reopened = vaultStateModule.vaultData;
    if (!reopened) throw new Error("Expected the retained vault to unlock");
    const [secret] = await reopened.vault.loadSecrets();
    if (!secret) throw new Error("Expected the retained secret");
    await expect(reopened.vault.decryptSecret(secret)).resolves.toContain("Retained local secret");
  } finally {
    pendingDetach.resolve(undefined);
  }
});

it("repairs an account password conflict while keeping the local vault key", async () => {
  const localPassword = "synthetic-profile-password";
  const accountPassword = "synthetic-restored-password";
  await application.restore();
  await vaultStateModule.setupMasterPassword(localPassword);
  await vaultStateModule.createVault("Local vault");
  const local = (await listVaults())[0];
  if (!local) throw new Error("Expected the local vault");
  await vaultStateModule.vaultData?.vault.encryptAndStore(secureNote("Local item"));
  const account = await openUserIdentity(OWNER_SCOPE, accountPassword);
  sdk.authenticate();
  await vi.waitFor(() => expect(vaultStateModule.accountConflict).toBe(true), { timeout: 10_000 });

  await expect(application.createAccountVault("Conflicting vault")).rejects.toThrow(
    "This account uses a different master password."
  );
  expect((await listVaults()).map(({ label }) => label)).toEqual(["Local vault"]);
  await application.changeMasterPassword(localPassword, accountPassword);
  expect(vaultStateModule.accountConflict).toBe(false);
  await application.createAccountVault("Account vault");
  await vaultStateModule.lockVault();
  await expect(vaultStateModule.unlockProfile(localPassword)).rejects.toThrow(
    "Wrong master password"
  );
  await vaultStateModule.unlockProfile(accountPassword);
  await vaultStateModule.selectVault(local);
  expect(await vaultStateModule.vaultData?.vault.loadSecrets()).toHaveLength(1);
  expect((await openUserIdentity(OWNER_SCOPE, accountPassword, false)).record.publicKey).toBe(
    account.record.publicKey
  );
}, 30000);

it("repairs an account password conflict when the account password is weak", async () => {
  const localPassword = "synthetic-profile-password";
  const weakPassword = "password1234";
  await application.restore();
  await vaultStateModule.setupMasterPassword(localPassword);
  await openUserIdentity(OWNER_SCOPE, weakPassword);
  sdk.authenticate();
  await vi.waitFor(() => expect(vaultStateModule.accountConflict).toBe(true), { timeout: 10_000 });

  await expect(application.changeMasterPassword(localPassword, "password4321")).rejects.toThrow(
    /common|guess/
  );
  expect(vaultStateModule.accountConflict).toBe(true);
  await application.changeMasterPassword(localPassword, weakPassword);
  expect(vaultStateModule.accountConflict).toBe(false);
  await expect(application.changeMasterPassword(weakPassword, weakPassword)).rejects.toThrow(
    /common|guess/
  );
}, 30000);

it("locks a logged-out local vault when sign-out has no sync attachment", async () => {
  await vaultStateModule.init();
  await vaultStateModule.setupMasterPassword("synthetic-local-password");
  await vaultStateModule.createVault("Local vault");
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

  expect(vaultStateModule.state.status).toBe("locked");
  expect(vaultStateModule.vaultData).toBeNull();
  await unlockTestVault("synthetic-local-password", identity);
  expect(vaultStateModule.vaultData?.vault.name).toBe("Local vault");
});

it("locks the vault when the SDK cannot attach synchronization", async () => {
  await vaultStateModule.init();
  await vaultStateModule.setupMasterPassword("synthetic-attach-password");
  await vaultStateModule.createVault("Failed attachment vault");
  const attach = sdk.attachSqlDatabase.getMockImplementation();
  if (!attach) throw new Error("Expected the attachment mock");
  sdk.attachSqlDatabase.mockImplementationOnce((_options: AttachOptions) => {
    throw new Error("Attachment failed");
  });
  const id = vaultStateModule.vaultData?.vault.id;
  if (!id) throw new Error("Expected the local vault");
  sdk.authenticate();
  await linkTestVault("synthetic-attach-password", id);
  await vi.waitFor(() => expect(application.syncStatus).toBe("error"));
  expect(application.isAuthenticated).toBe(true);
  sdk.attachSqlDatabase.mockImplementation((options: AttachOptions) => attach(options));

  await application.signout();

  expect(vaultStateModule.state.status).toBe("locked");
  expect(vaultStateModule.vaultData).toBeNull();
});

it("keeps authenticated synchronization active after the vault locks", async () => {
  await vaultStateModule.init();
  await vaultStateModule.setupMasterPassword("synthetic-locked-sync-password");
  await vaultStateModule.createVault("Locked sync vault");
  const id = vaultStateModule.vaultData?.vault.id;
  if (!id) throw new Error("Expected the local vault");
  sdk.authenticate();
  await linkTestVault("synthetic-locked-sync-password", id);
  await vaultStateModule.lockVault();

  expect(application.isAuthenticated).toBe(true);
  expect(vaultStateModule.state.status).toBe("locked");
  expect(sdk.attachments.every((attachment) => !attachment.detach.mock.calls.length)).toBe(true);
  if (!reportSyncStatus) throw new Error("Expected the SDK sync status callback");
  const identityDatabase = await userIdentityDatabaseName(OWNER_SCOPE);
  reportSyncStatus({ status: "synced", databaseName: identityDatabase });
  reportSyncStatus({ status: "synced", databaseName: PRIMARY_VAULT_DATABASE_NAME });
  expect(application.syncStatus).toBe("synced");
  expect(application.syncStatuses[PRIMARY_VAULT_DATABASE_NAME]).toBe("synced");
  expect(application.syncStatuses[identityDatabase]).toBe("synced");
});

it("unlocks and reads a local vault while authenticated and offline without network requests", async () => {
  const password = "synthetic-authenticated-offline-password";
  await vaultStateModule.init();
  await vaultStateModule.setupMasterPassword(password);
  await vaultStateModule.createVault("Authenticated offline vault");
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
  await vi.waitFor(() => expect(application.accountRestore).toBe("ready"));
  expect(sdk.attachSqlDatabase).not.toHaveBeenCalled();
  expect(application.isAuthenticated).toBe(true);

  const onlineDescriptor = Object.getOwnPropertyDescriptor(navigator, "onLine");
  Object.defineProperty(navigator, "onLine", { configurable: true, value: false });
  const fetchRequests = vi.fn((..._args: Parameters<typeof fetch>) =>
    Promise.reject(new TypeError("Network is offline"))
  );
  vi.stubGlobal("fetch", fetchRequests);
  try {
    expect(navigator.onLine).toBe(false);
    await unlockTestVault(password, identity);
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
  await vaultStateModule.setupMasterPassword(password);
  await vaultStateModule.createVault("Detach failure vault");
  const active = vaultStateModule.vaultData;
  if (!active) throw new Error("Expected the new vault to be unlocked");
  await active.vault.encryptAndStore(secureNote("Retained after detach failure"));
  sdk.authenticate();
  const identity = await linkTestVault(password, active.vault.id);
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
  expect(vaultStateModule.state.status).toBe("locked");
  expect(vaultStateModule.vaultData).toBeNull();
  await unlockTestVault(password, identity);
  const reopened = vaultStateModule.vaultData;
  if (!reopened) throw new Error("Expected local data to remain unlockable");
  const [secret] = await reopened.vault.loadSecrets();
  if (!secret) throw new Error("Expected the retained local secret");
  await expect(reopened.vault.decryptSecret(secret)).resolves.toContain(
    "Retained after detach failure"
  );

  await application.signout();
  // Only the attachment whose first release failed detaches again.
  expect(sdk.attachments.map((attachment) => attachment.detach.mock.calls.length).sort()).toEqual([
    1, 2,
  ]);
  expect(application.logoutError).toBeNull();
  expect(vaultStateModule.vaultData).toBeNull();
  const unlockedAgain = await unlockTestVault(password, identity);
  expect(unlockedAgain).toBeUndefined();
  expect(vaultStateModule.vaultData?.vault.name).toBe("Detach failure vault");
});

it("invites a member subject with full access and starts the grant pending with no key material", async () => {
  const password = "synthetic-invite-password";
  const vault = await startSharedVault(password);

  await application.inviteMember(MEMBER_SUBJECT);

  expect(storage.putResourceGrant).toHaveBeenCalledWith("sql", RESOURCE_ID, {
    memberSubject: MEMBER_SUBJECT,
    role: "read-write",
  });
  expect(storage.grants()).toEqual([
    {
      memberSubject: MEMBER_SUBJECT,
      ownerSubject: OWNER_SUBJECT,
      resourceId: RESOURCE_ID,
      role: "read-write",
      publicKey: "",
      wrappedKey: "",
      state: "pending",
    },
  ]);
  expect(application.members).toEqual([
    { subject: MEMBER_SUBJECT, role: "read-write", state: "pending" },
  ]);
  expect(application.memberError).toBeNull();
  expect(vault.databaseName).toBe(PRIMARY_VAULT_DATABASE_NAME);
});

it("refuses a blank member subject and a duplicate or self invite", async () => {
  await startSharedVault("synthetic-invite-refusal-password");

  await expect(application.inviteMember("   ")).rejects.toThrow("Enter the person's sharing ID.");
  await expect(application.inviteMember(OWNER_SUBJECT)).rejects.toThrow(
    "This is your own sharing ID."
  );
  expect(storage.putResourceGrant).not.toHaveBeenCalled();

  await application.inviteMember(MEMBER_SUBJECT);
  await expect(application.inviteMember(MEMBER_SUBJECT)).rejects.toThrow(
    "This person already has an invite or access."
  );
  expect(storage.putResourceGrant).toHaveBeenCalledTimes(1);
});

it("reports a failed invite to the form, but not a failed refresh after a sent invite", async () => {
  await startSharedVault("synthetic-invite-failure-password");

  storage.putResourceGrant.mockRejectedValueOnce(new DatabaseOperationError(503));
  await expect(application.inviteMember(MEMBER_SUBJECT)).rejects.toThrow(DatabaseOperationError);
  expect(storage.grants()).toEqual([]);

  storage.listOwnedResourceGrants
    .mockResolvedValueOnce([])
    .mockRejectedValueOnce(new DatabaseOperationError(503));
  await application.inviteMember(MEMBER_SUBJECT);
  expect(storage.grants()).toMatchObject([{ memberSubject: MEMBER_SUBJECT, state: "pending" }]);
  expect(application.memberError).toBe("Your server could not do this. Try again later.");
});

it("shows the member list with role and state, and a keyed grant is visible to the owner", async () => {
  const password = "synthetic-member-list-password";
  await startSharedVault(password);
  await application.inviteMember(MEMBER_SUBJECT);
  const member = await createMemberIdentity();
  storage.submitMemberPublicKey(MEMBER_SUBJECT, member.publicKey);

  // No vault key is available while the vault is locked, so the keyed state stays visible.
  await vaultStateModule.lockVault();
  await application.refreshMembers();

  expect(application.members).toEqual([
    { subject: MEMBER_SUBJECT, role: "read-write", state: "keyed" },
  ]);
  expect(storage.wrapResourceGrant).not.toHaveBeenCalled();
  expect(application.memberError).toBeNull();
});

it("wraps the vault key to the submitted public key on a wakeup and stores the protected key", async () => {
  const password = "synthetic-wrap-password";
  const vault = await startSharedVault(password);
  const vaultId = vault.id;
  await application.inviteMember(MEMBER_SUBJECT);
  const member = await createMemberIdentity();
  storage.submitMemberPublicKey(MEMBER_SUBJECT, member.publicKey);

  dispatchWake("focus");
  await vi.waitFor(() => expect(storage.wrapResourceGrant).toHaveBeenCalledTimes(1));

  const [wrapCall] = storage.wrapResourceGrant.mock.calls;
  if (!wrapCall) throw new Error("Expected the stored protected key");
  const [kind, resourceId, memberSubject, wrappedKey] = wrapCall;
  expect(kind).toBe("sql");
  expect(resourceId).toBe(RESOURCE_ID);
  expect(memberSubject).toBe(MEMBER_SUBJECT);
  expect(application.members).toEqual([
    { subject: MEMBER_SUBJECT, role: "read-write", state: "ready" },
  ]);

  const owner = await readOwnerVaultKey(password, vaultId);
  const plaintext = new Uint8Array(
    await crypto.subtle.decrypt({ name: "RSA-OAEP" }, member.privateKey, fromBase64(wrappedKey))
  );
  const header = JSON.parse(new TextDecoder().decode(plaintext.subarray(0, -32)));
  expect(header).toEqual(["password-manager/vault-key", vaultId, owner.createdAt]);
  expect(plaintext.slice(-32)).toEqual(owner.key);
});

it("does not wrap a ready or claimed grant again", async () => {
  await startSharedVault("synthetic-rewrap-password");
  await application.inviteMember(MEMBER_SUBJECT);
  const member = await createMemberIdentity();
  storage.submitMemberPublicKey(MEMBER_SUBJECT, member.publicKey);

  dispatchWake("focus");
  await vi.waitFor(() => expect(storage.wrapResourceGrant).toHaveBeenCalledTimes(1));

  const reads = storage.listOwnedResourceGrants.mock.calls.length;
  dispatchVisibility();
  await vi.waitFor(() => expect(storage.listOwnedResourceGrants).toHaveBeenCalledTimes(reads + 1));
  expect(storage.wrapResourceGrant).toHaveBeenCalledTimes(1);

  storage.claimGrant(MEMBER_SUBJECT);
  dispatchWake("pageshow");
  await vi.waitFor(() => expect(application.members[0]?.state).toBe("claimed"));

  expect(storage.wrapResourceGrant).toHaveBeenCalledTimes(1);
  expect(application.memberError).toBeNull();
});

it("refuses to wrap a revoked grant and shows the revoked state", async () => {
  await startSharedVault("synthetic-revoked-password");
  await application.inviteMember(MEMBER_SUBJECT);
  const member = await createMemberIdentity();
  storage.submitMemberPublicKey(MEMBER_SUBJECT, member.publicKey);
  dispatchWake("focus");
  await vi.waitFor(() => expect(storage.wrapResourceGrant).toHaveBeenCalledTimes(1));
  expect(application.members[0]?.state).toBe("ready");

  await application.revokeMember(MEMBER_SUBJECT);

  expect(storage.revokeResourceGrant).toHaveBeenCalledWith("sql", RESOURCE_ID, MEMBER_SUBJECT);
  expect(storage.grants()).toEqual([]);
  expect(application.members).toEqual([
    { subject: MEMBER_SUBJECT, role: "read-write", state: "revoked" },
  ]);
  const listed = storage.listOwnedResourceGrants.mock.calls.length;
  dispatchWake("focus");
  await vi.waitFor(() =>
    expect(storage.listOwnedResourceGrants.mock.calls.length).toBeGreaterThan(listed)
  );
  expect(storage.wrapResourceGrant).toHaveBeenCalledTimes(1);
  expect(application.members).toEqual([
    { subject: MEMBER_SUBJECT, role: "read-write", state: "revoked" },
  ]);
});

it("keeps the revoked state when an earlier refresh finishes after the revoke", async () => {
  await startSharedVault("synthetic-revoke-race-password");
  await application.inviteMember(MEMBER_SUBJECT);
  const before = await storage.listOwnedResourceGrants("sql", RESOURCE_ID);
  const listing = Promise.withResolvers<typeof before>();
  const listed = storage.listOwnedResourceGrants.mock.calls.length;
  storage.listOwnedResourceGrants.mockImplementationOnce(() => listing.promise);
  const refresh = application.refreshMembers();
  await vi.waitFor(() =>
    expect(storage.listOwnedResourceGrants.mock.calls.length).toBeGreaterThan(listed)
  );

  const revoke = application.revokeMember(MEMBER_SUBJECT);
  await vi.waitFor(() => expect(storage.grants()).toEqual([]));
  listing.resolve(before);
  await Promise.all([refresh, revoke]);
  await application.refreshMembers();

  expect(application.members).toEqual([
    { subject: MEMBER_SUBJECT, role: "read-write", state: "revoked" },
  ]);
});

it("keeps the member listed when a refresh runs during a revoke", async () => {
  await startSharedVault("synthetic-revoke-refresh-password");
  await application.inviteMember(MEMBER_SUBJECT);
  const response = Promise.withResolvers<void>();
  const revokeGrant = storage.revokeResourceGrant.getMockImplementation();
  if (!revokeGrant) throw new Error("Expected the synthetic revoke");
  storage.revokeResourceGrant.mockImplementationOnce(async (...args) => {
    revokeGrant(...args);
    await response.promise;
  });

  const revoke = application.revokeMember(MEMBER_SUBJECT);
  await vi.waitFor(() => expect(storage.grants()).toEqual([]));
  await application.refreshMembers();
  expect(application.members.map((member) => member.subject)).toEqual([MEMBER_SUBJECT]);

  response.resolve();
  await revoke;
  expect(application.members).toEqual([
    { subject: MEMBER_SUBJECT, role: "read-write", state: "revoked" },
  ]);
});

it("revokes a pending, keyed, ready, or claimed grant", async () => {
  await startSharedVault("synthetic-revoke-states-password");
  const member = await createMemberIdentity();
  const pending = "pending@unified.localhost";
  const keyed = "keyed@unified.localhost";
  const ready = "ready@unified.localhost";
  const claimed = "claimed@unified.localhost";

  await application.inviteMember(pending);
  expect(application.members.map((entry) => entry.state)).toEqual(["pending"]);
  await application.revokeMember(pending);

  await application.inviteMember(keyed);
  storage.submitMemberPublicKey(keyed, member.publicKey);
  await vaultStateModule.lockVault();
  await application.refreshMembers();
  expect(application.members.map((entry) => entry.state)).toEqual(["keyed", "revoked"]);
  const [identity] = await listVaults();
  if (!identity) throw new Error("Expected the vault identity");
  await unlockTestVault("synthetic-revoke-states-password", identity);
  await application.revokeMember(keyed);

  await application.inviteMember(ready);
  storage.submitMemberPublicKey(ready, member.publicKey);
  dispatchWake("focus");
  await vi.waitFor(() => expect(storage.wrapResourceGrant).toHaveBeenCalledTimes(1));
  expect(application.members.map((entry) => entry.state)).toEqual(["revoked", "revoked", "ready"]);
  await application.revokeMember(ready);

  await application.inviteMember(claimed);
  storage.submitMemberPublicKey(claimed, member.publicKey);
  dispatchWake("focus");
  await vi.waitFor(() => expect(storage.wrapResourceGrant).toHaveBeenCalledTimes(2));
  storage.claimGrant(claimed);
  await application.refreshMembers();
  expect(application.members.map((entry) => entry.state)).toEqual([
    "claimed",
    "revoked",
    "revoked",
    "revoked",
  ]);
  await application.revokeMember(claimed);

  for (const subject of [pending, keyed, ready, claimed]) {
    expect(storage.revokeResourceGrant).toHaveBeenCalledWith("sql", RESOURCE_ID, subject);
  }
  expect(storage.grants()).toEqual([]);
  expect(application.members.map((entry) => entry.state)).toEqual([
    "revoked",
    "revoked",
    "revoked",
    "revoked",
  ]);
});

it("keeps the member list while the vault is locked and wraps only while it is unlocked", async () => {
  const password = "synthetic-locked-members-password";
  await startSharedVault(password);
  await application.inviteMember(MEMBER_SUBJECT);
  const member = await createMemberIdentity();
  storage.submitMemberPublicKey(MEMBER_SUBJECT, member.publicKey);

  await vaultStateModule.lockVault();
  dispatchWake("focus");
  await vi.waitFor(() => expect(application.members[0]?.state).toBe("keyed"));

  expect(application.members).toEqual([
    { subject: MEMBER_SUBJECT, role: "read-write", state: "keyed" },
  ]);
  expect(storage.wrapResourceGrant).not.toHaveBeenCalled();
  expect(application.memberError).toBeNull();

  const [identity] = await listVaults();
  if (!identity) throw new Error("Expected the vault identity");
  await unlockTestVault(password, identity);
  dispatchWake("pageshow");
  await vi.waitFor(() => expect(storage.wrapResourceGrant).toHaveBeenCalledTimes(1));
  expect(application.members[0]?.state).toBe("ready");
});

/** The owner's wrap, rebuilt from the documented format, as the server carries it. */
async function wrapVaultKeyForMember(
  publicKey: string,
  vaultId: string,
  createdAt: string,
  vaultKey: Uint8Array
): Promise<string> {
  const key = await crypto.subtle.importKey(
    "spki",
    fromBase64(publicKey),
    { name: "RSA-OAEP", hash: "SHA-256" },
    true,
    ["encrypt"]
  );
  const header = new TextEncoder().encode(
    JSON.stringify(["password-manager/vault-key", vaultId, createdAt])
  );
  const plaintext = new Uint8Array([...header, ...vaultKey]);
  return toBase64(await crypto.subtle.encrypt({ name: "RSA-OAEP" }, key, plaintext));
}

/** The member's own protected key row, read as an independent source of truth. */
async function readMemberVaultKeyRow(databaseName: string, vaultId: string) {
  const opened = await getStorageClient(databaseName);
  try {
    const [row] = await opened.client.execute(
      "SELECT ciphertext FROM protected_vault_keys WHERE vault_id = ?",
      (row) => parseText(row, "ciphertext"),
      dbParams(vaultId)
    );
    if (!row) throw new Error("Expected the member's protected key row");
    return row;
  } finally {
    opened.close();
  }
}

it("lists the grants addressed to the member's subject after sign-in, with role and state", async () => {
  await application.restore();
  await vaultStateModule.init();
  await storage.putResourceGrant("sql", RESOURCE_ID, {
    memberSubject: MEMBER_SUBJECT,
    role: "read-only",
  });
  storage.signInAs(MEMBER_SUBJECT);
  sdk.authenticate(MEMBER_SUBJECT);

  await vi.waitFor(() => expect(storage.listResourceGrants).toHaveBeenCalledWith("sql"));
  expect(application.invites).toEqual([
    { resourceId: RESOURCE_ID, ownerSubject: OWNER_SUBJECT, role: "read-only", state: "pending" },
  ]);
  expect(application.inviteError).toBeNull();
  expect(storage.submitResourceGrantPublicKey).not.toHaveBeenCalled();
});

async function unlockMemberAccount(password: string) {
  await vi.waitFor(() => expect(application.accountRestore).toBe("ready"));
  await vaultStateModule.setupMasterPassword(password);
  await application.createAccountVault("Member account vault");
}

it("submits the unlocked account public key into a pending grant", async () => {
  const memberPassword = "synthetic-member-join-password";
  const vaultId = crypto.randomUUID();
  const createdAt = new Date().toISOString();
  const vaultKey = crypto.getRandomValues(new Uint8Array(32));
  storage.publishVaultName(vaultId, "Family vault", createdAt);
  await storage.putResourceGrant("sql", RESOURCE_ID, {
    memberSubject: MEMBER_SUBJECT,
    role: "read-write",
  });
  storage.signInAs(MEMBER_SUBJECT);
  sdk.authenticate(MEMBER_SUBJECT);
  await vi.waitFor(() => expect(application.invites).toHaveLength(1));

  await unlockMemberAccount(memberPassword);
  await application.acceptInvite(RESOURCE_ID);

  const identity = await openUserIdentity(MEMBER_SCOPE, memberPassword, false);
  expect(storage.submitResourceGrantPublicKey).toHaveBeenCalledWith(
    "sql",
    RESOURCE_ID,
    identity.record.publicKey
  );
  expect(storage.grants().map((row) => row.state)).toEqual(["keyed"]);
  // A grant with no key material writes no local vault database and claims nothing.
  expect(storage.claimResourceGrant).not.toHaveBeenCalled();
  expect((await listVaults()).map(({ label }) => label)).toEqual(["Member account vault"]);
  expect(application.invites).toEqual([
    { resourceId: RESOURCE_ID, ownerSubject: OWNER_SUBJECT, role: "read-write", state: "keyed" },
  ]);
  expect(application.inviteError).toBeNull();

  // The owner wraps the vault key to the submitted public key.
  await storage.wrapResourceGrant(
    "sql",
    RESOURCE_ID,
    MEMBER_SUBJECT,
    await wrapVaultKeyForMember(identity.record.publicKey, vaultId, createdAt, vaultKey)
  );
});

it("joins a ready grant with the member's own password, claims it, and attaches by Resource ID", async () => {
  await application.restore();
  const memberPassword = "synthetic-member-own-password";
  const vaultId = crypto.randomUUID();
  const createdAt = new Date().toISOString();
  const vaultKey = crypto.getRandomValues(new Uint8Array(32));
  storage.publishVaultName(vaultId, "Family vault", createdAt);
  await storage.putResourceGrant("sql", RESOURCE_ID, {
    memberSubject: MEMBER_SUBJECT,
    role: "read-write",
  });
  storage.signInAs(MEMBER_SUBJECT);
  sdk.authenticate(MEMBER_SUBJECT);
  await vi.waitFor(() => expect(application.invites).toHaveLength(1));
  await unlockMemberAccount(memberPassword);
  await application.acceptInvite(RESOURCE_ID);
  const identity = await openUserIdentity(MEMBER_SCOPE, memberPassword, false);
  await storage.wrapResourceGrant(
    "sql",
    RESOURCE_ID,
    MEMBER_SUBJECT,
    await wrapVaultKeyForMember(identity.record.publicKey, vaultId, createdAt, vaultKey)
  );

  await application.acceptInvite(RESOURCE_ID);

  expect(storage.claimResourceGrant).toHaveBeenCalledWith("sql", RESOURCE_ID);
  const [attachment] = sdk.attachSqlDatabase.mock.calls
    .map(([options]) => options)
    .filter((options) => options.resourceId === RESOURCE_ID);
  if (!attachment) throw new Error("Expected an attachment for the shared vault database");
  expect(attachment.resourceId).toBe(RESOURCE_ID);
  expect(application.invites).toEqual([
    { resourceId: RESOURCE_ID, ownerSubject: OWNER_SUBJECT, role: "read-write", state: "claimed" },
  ]);
  expect(application.inviteError).toBeNull();
  expect(vaultStateModule.state.status).toBe("unlocked");
  const unlocked = vaultStateModule.vaultData;
  if (!unlocked) throw new Error("Expected the shared vault to unlock");
  expect(unlocked.vault.id).toBe(vaultId);
  const { databaseName } = unlocked.vault;
  expect(unlocked.vault.name).toBe("Family vault");
  expect((await listVaults()).filter(({ databaseName: name }) => name === databaseName)).toEqual([
    { id: vaultId, label: "Family vault", status: "ready", databaseName, subject: MEMBER_SCOPE },
  ]);

  const ciphertext = await readMemberVaultKeyRow(databaseName, vaultId);
  const header = new TextEncoder().encode(
    JSON.stringify(["password-manager/vault-key", vaultId, createdAt])
  );
  const plaintext = new Uint8Array(
    await crypto.subtle.decrypt({ name: "RSA-OAEP" }, identity.privateKey, fromBase64(ciphertext))
  );
  expect(plaintext.slice(0, header.length)).toEqual(header);
  expect(plaintext.slice(header.length)).toEqual(vaultKey);
});

it("accepts one of two waiting invites and leaves the other one as it is", async () => {
  await application.restore();
  const password = "synthetic-one-invite-password";
  const vaultId = crypto.randomUUID();
  const createdAt = new Date().toISOString();
  storage.publishVaultName(vaultId, "Family vault", createdAt);
  for (const resourceId of [OTHER_RESOURCE_ID, RESOURCE_ID])
    await storage.putResourceGrant("sql", resourceId, {
      memberSubject: MEMBER_SUBJECT,
      role: "read-write",
    });
  storage.signInAs(MEMBER_SUBJECT);
  sdk.authenticate(MEMBER_SUBJECT);
  await vi.waitFor(() => expect(application.invites).toHaveLength(2));
  await unlockMemberAccount(password);
  const identity = await openUserIdentity(MEMBER_SCOPE, password, false);
  const inviteStates = () =>
    Object.fromEntries(application.invites.map(({ resourceId, state }) => [resourceId, state]));

  await application.acceptInvite(RESOURCE_ID);
  expect(inviteStates()).toEqual({ [OTHER_RESOURCE_ID]: "pending", [RESOURCE_ID]: "keyed" });

  // The other invite is ready to open, but the User did not choose it.
  await storage.submitResourceGrantPublicKey("sql", OTHER_RESOURCE_ID, identity.record.publicKey);
  for (const [resourceId, id] of [
    [OTHER_RESOURCE_ID, crypto.randomUUID()],
    [RESOURCE_ID, vaultId],
  ] as const)
    await storage.wrapResourceGrant(
      "sql",
      resourceId,
      MEMBER_SUBJECT,
      await wrapVaultKeyForMember(
        identity.record.publicKey,
        id,
        createdAt,
        crypto.getRandomValues(new Uint8Array(32))
      )
    );
  await application.acceptInvite(RESOURCE_ID);

  expect(inviteStates()).toEqual({ [OTHER_RESOURCE_ID]: "ready", [RESOURCE_ID]: "claimed" });
  expect(storage.claimResourceGrant.mock.calls).toEqual([["sql", RESOURCE_ID]]);
  expect(vaultStateModule.vaultData?.vault.id).toBe(vaultId);
  expect((await listVaults()).map(({ label }) => label).sort()).toEqual([
    "Family vault",
    "Member account vault",
  ]);
});

it("reports a failed invite to its caller and still accepts another invite", async () => {
  for (const resourceId of [OTHER_RESOURCE_ID, RESOURCE_ID])
    await storage.putResourceGrant("sql", resourceId, {
      memberSubject: MEMBER_SUBJECT,
      role: "read-write",
    });
  storage.signInAs(MEMBER_SUBJECT);
  await application.restore();
  sdk.authenticate(MEMBER_SUBJECT);
  await vi.waitFor(() => expect(application.invites).toHaveLength(2));
  await unlockMemberAccount("synthetic-failed-invite-password");
  storage.submitResourceGrantPublicKey.mockRejectedValueOnce(new DatabaseOperationError(403));

  await expect(application.acceptInvite(OTHER_RESOURCE_ID)).rejects.toThrow(DatabaseOperationError);
  await application.acceptInvite(RESOURCE_ID);

  expect(application.invites.map(({ resourceId, state }) => [resourceId, state])).toEqual([
    [OTHER_RESOURCE_ID, "pending"],
    [RESOURCE_ID, "keyed"],
  ]);
  expect(application.inviteError).toBeNull();
});

it("explains an invite that the owner withdrew and a key this account cannot open", async () => {
  await storage.putResourceGrant("sql", RESOURCE_ID, {
    memberSubject: MEMBER_SUBJECT,
    role: "read-write",
  });
  storage.signInAs(MEMBER_SUBJECT);
  await application.restore();
  sdk.authenticate(MEMBER_SUBJECT);
  await vi.waitFor(() => expect(application.invites).toHaveLength(1));
  await unlockMemberAccount("synthetic-withdrawn-invite-password");

  const stranger = await createMemberIdentity();
  await storage.submitResourceGrantPublicKey("sql", RESOURCE_ID, stranger.publicKey);
  await storage.wrapResourceGrant(
    "sql",
    RESOURCE_ID,
    MEMBER_SUBJECT,
    await wrapVaultKeyForMember(
      stranger.publicKey,
      crypto.randomUUID(),
      new Date().toISOString(),
      crypto.getRandomValues(new Uint8Array(32))
    )
  );
  await expect(application.acceptInvite(RESOURCE_ID)).rejects.toThrow("new invite");
  expect(storage.claimResourceGrant).not.toHaveBeenCalled();

  await storage.revokeResourceGrant("sql", RESOURCE_ID, MEMBER_SUBJECT);
  await expect(application.acceptInvite(RESOURCE_ID)).rejects.toThrow("no longer available");
});

/**
 * Joins one shared vault as the member: the invite is accepted, the owner wraps the vault key to
 * the submitted public key, and the application opens the vault with the member's own password.
 */
async function joinAsMember(role: ResourceMemberRole, password: string) {
  const vaultId = crypto.randomUUID();
  const createdAt = new Date().toISOString();
  const vaultKey = crypto.getRandomValues(new Uint8Array(32));
  storage.publishVaultName(vaultId, "Family vault", createdAt);
  await storage.putResourceGrant("sql", RESOURCE_ID, { memberSubject: MEMBER_SUBJECT, role });
  storage.signInAs(MEMBER_SUBJECT);
  sdk.authenticate(MEMBER_SUBJECT);
  await vi.waitFor(() => expect(application.invites).toHaveLength(1));
  await unlockMemberAccount(password);
  await application.acceptInvite(RESOURCE_ID);
  const identity = await openUserIdentity(MEMBER_SCOPE, password, false);
  await storage.wrapResourceGrant(
    "sql",
    RESOURCE_ID,
    MEMBER_SUBJECT,
    await wrapVaultKeyForMember(identity.record.publicKey, vaultId, createdAt, vaultKey)
  );
  await application.acceptInvite(RESOURCE_ID);
  if (!vaultStateModule.vaultData) throw new Error("Expected the shared vault to unlock");
  return {
    identity,
    unlocked: vaultStateModule.vaultData.vault,
    vault: {
      vaultId,
      createdAt,
      vaultKey,
      databaseName: vaultStateModule.vaultData.vault.databaseName,
    },
  };
}

it("shows the server's denial for a read-only member's write and keeps the local edit", async () => {
  const password = "synthetic-read-only-password";
  const { unlocked, vault } = await joinAsMember("read-only", password);
  expect(storage.grants().map((row) => row.state)).toEqual(["claimed"]);

  await unlocked.encryptAndStore(secureNote("Member note"));

  // The server refuses the write for a read-only member, and the exchange reports the denial.
  if (!reportSyncStatus) throw new Error("Expected the SDK sync status callback");
  reportSyncStatus({
    status: "error",
    error: new SyncError("auth", "Sync authorization rejected"),
    databaseName: vault.databaseName,
  });

  expect(application.syncStatuses[vault.databaseName]).toBe("error");
  expect(application.syncError).toContain("read-only access");
  const [secret] = await unlocked.loadSecrets();
  if (!secret) throw new Error("Expected the local edit to stay in the vault");
  expect(await unlocked.decryptSecret(secret)).toContain("Member note");
});

it("re-wraps only the member's own identity key on a password change", async () => {
  const password = "synthetic-member-change-password";
  const newPassword = "synthetic-member-changed-password";
  const { identity, unlocked, vault } = await joinAsMember("read-write", password);
  await unlocked.encryptAndStore(secureNote("Shared note"));
  const before = await readMemberVaultKeyRow(vault.databaseName, vault.vaultId);
  const [grant] = storage.grants();
  if (!grant) throw new Error("Expected the grant");

  await application.changeMasterPassword(password, newPassword);

  const after = await openUserIdentity(MEMBER_SCOPE, newPassword, false);
  expect(after.record.publicKey).toBe(identity.record.publicKey);
  expect(after.record.ciphertext).not.toBe(identity.record.ciphertext);
  // The vault key row and the owner's access are untouched by a member's password change.
  expect(await readMemberVaultKeyRow(vault.databaseName, vault.vaultId)).toBe(before);
  expect(storage.grants()).toEqual([grant]);

  await vaultStateModule.lockVault();
  const listed = (await listVaults()).find(({ id }) => id === vault.vaultId);
  if (!listed) throw new Error("Expected the joined vault");
  await unlockTestVault(newPassword, listed);
  const reopened = vaultStateModule.vaultData;
  if (!reopened) throw new Error("Expected the vault to unlock again");
  const [secret] = await reopened.vault.loadSecrets();
  if (!secret) throw new Error("Expected the retained secret");
  expect(await reopened.vault.decryptSecret(secret)).toContain("Shared note");
});

it("denies a revoked member's later exchange and still unlocks the local copy offline", async () => {
  const password = "synthetic-revoked-member-password";
  const { unlocked, vault } = await joinAsMember("read-write", password);
  await unlocked.encryptAndStore(secureNote("Kept note"));

  await storage.revokeResourceGrant("sql", RESOURCE_ID, MEMBER_SUBJECT);
  dispatchWake("online");
  await vi.waitFor(() => expect(application.invites).toEqual([]));

  if (!reportSyncStatus) throw new Error("Expected the SDK sync status callback");
  reportSyncStatus({
    status: "error",
    error: new SyncError("auth", "Sync authorization rejected"),
    databaseName: vault.databaseName,
  });
  expect(application.syncError).toContain("access ended");

  await application.signout();
  const onlineDescriptor = Object.getOwnPropertyDescriptor(navigator, "onLine");
  Object.defineProperty(navigator, "onLine", { configurable: true, value: false });
  const fetchRequests = vi.fn((..._args: Parameters<typeof fetch>) =>
    Promise.reject(new TypeError("Network is offline"))
  );
  vi.stubGlobal("fetch", fetchRequests);
  try {
    const listed = (await listVaults()).find(({ id }) => id === vault.vaultId);
    if (!listed) throw new Error("Expected the retained shared vault");
    await unlockTestVault(password, listed);
    expect(vaultStateModule.vaultData?.vault.id).toBe(vault.vaultId);
    expect(fetchRequests).not.toHaveBeenCalled();
  } finally {
    vi.unstubAllGlobals();
    if (onlineDescriptor) Object.defineProperty(navigator, "onLine", onlineDescriptor);
    else Reflect.deleteProperty(navigator, "onLine");
  }
});

it("claims a re-invited grant for a vault this device already holds", async () => {
  const password = "synthetic-re-invited-password";
  const { identity, vault } = await joinAsMember("read-only", password);
  expect(storage.grants().map((row) => row.state)).toEqual(["claimed"]);

  await storage.revokeResourceGrant("sql", RESOURCE_ID, MEMBER_SUBJECT);
  dispatchWake("online");
  await vi.waitFor(() => expect(application.invites).toEqual([]));

  await storage.putResourceGrant("sql", RESOURCE_ID, {
    memberSubject: MEMBER_SUBJECT,
    role: "read-write",
  });
  dispatchWake("online");
  await vi.waitFor(() =>
    expect(application.invites).toEqual([
      {
        resourceId: RESOURCE_ID,
        ownerSubject: OWNER_SUBJECT,
        role: "read-write",
        state: "pending",
      },
    ])
  );

  await application.acceptInvite(RESOURCE_ID);
  expect(storage.grants().map((row) => row.state)).toEqual(["keyed"]);

  await storage.wrapResourceGrant(
    "sql",
    RESOURCE_ID,
    MEMBER_SUBJECT,
    await wrapVaultKeyForMember(
      identity.record.publicKey,
      vault.vaultId,
      vault.createdAt,
      vault.vaultKey
    )
  );
  await application.acceptInvite(RESOURCE_ID);

  expect(storage.grants().map((row) => row.state)).toEqual(["claimed"]);
  expect(application.invites).toEqual([
    { resourceId: RESOURCE_ID, ownerSubject: OWNER_SUBJECT, role: "read-write", state: "claimed" },
  ]);
  // The re-invite reopens the held vault instead of writing a second local database.
  expect((await listVaults()).filter(({ id }) => id === vault.vaultId)).toEqual([
    {
      id: vault.vaultId,
      label: "Family vault",
      status: "ready",
      databaseName: vault.databaseName,
      subject: MEMBER_SCOPE,
    },
  ]);
  expect(vaultStateModule.state.status).toBe("unlocked");
  expect(vaultStateModule.vaultData?.vault.id).toBe(vault.vaultId);
});

it("keeps both owned vaults and the identity attached when binding a Room", async () => {
  const password = "synthetic-room-vault-password";
  await application.restore();
  await vaultStateModule.init();
  await vaultStateModule.setupMasterPassword(password);
  await vaultStateModule.createVault("Primary vault");
  const id = vaultStateModule.vaultData?.vault.id;
  if (!id) throw new Error("Expected a local vault to link");
  sdk.authenticate();
  await linkTestVault(password, id);
  await application.createAccountVault("Room vault");
  const databaseName = vaultStateModule.vaultData?.vault.databaseName;
  expect(databaseName).not.toEqual(PRIMARY_VAULT_DATABASE_NAME);
  await application.refreshVaultSync();
  await vi.waitFor(() => expect(sdk.attachments).toHaveLength(3));
  await expect(
    application.deviceSync.createRoom({ details: PRIMARY_VAULT_DATABASE_NAME })
  ).rejects.toThrow("The selected vault changed");
  const room = await application.deviceSync.createRoom({ details: databaseName });
  try {
    expect(room.details).toEqual({ databaseName });
    await vi.waitFor(() => expect(application.roomDatabase).toBe(databaseName));
    expect(application.syncStatuses[PRIMARY_VAULT_DATABASE_NAME]).toBeDefined();
    expect(application.syncStatuses[await userIdentityDatabaseName(OWNER_SCOPE)]).toBeDefined();
    if (!databaseName) throw new Error("Expected the active vault database");
    expect(application.syncStatuses[databaseName]).toBeDefined();
    for (const attachment of sdk.attachments) expect(attachment.detach).not.toHaveBeenCalled();
  } finally {
    await application.deviceSync.leaveRoom(room.revision);
  }
});

it("signs out after another tab removes the saved server", async () => {
  sdk.authenticate();
  const { env } = await import("$env/dynamic/public");
  const origin = env["PUBLIC_UNIFIED_ORIGIN"];
  env["PUBLIC_UNIFIED_ORIGIN"] = undefined;
  try {
    expect(application.nodeOrigin).toBeUndefined();
    await application.signout();
    expect(application.logoutError).toBeNull();
    expect(application.isAuthenticated).toBe(false);
  } finally {
    if (origin !== undefined) env["PUBLIC_UNIFIED_ORIGIN"] = origin;
  }
});
