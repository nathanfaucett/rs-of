// @vitest-environment playwright

import type {
  ApplicationSdk,
  ApplicationSyncStatus,
  ResourceMemberRole,
  Session,
} from "@ofsdk/sdk";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import { openUserIdentity, userIdentityDatabaseName } from "$lib/user-identity";
import { LOCAL_IDENTITY_SUBJECT } from "$lib/vault/encrypted-vault";
import { fromBase64, toBase64 } from "$lib/vault/storage/crypto";
import { readProtectedVaultKey } from "$lib/vault/storage/protected-vault-key";
import { dbParams, PRIMARY_VAULT_DATABASE_NAME, parseText } from "$lib/vault/storage/vault-format";
import { listVaults } from "$lib/vault/vault";
import { clearStorage, getStorageClient, secureNote } from "../../test/utils";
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
const OWNER_SUBJECT = "owner@unified.localhost";
const MEMBER_SUBJECT = "member@unified.localhost";
const OWNER_IDENTITY = {
  issuer: "https://unified.localhost:1355",
  subject: OWNER_SUBJECT,
  application: "password-manager",
  clientId: "password-manager-client",
};

/** The Storage grant routes, with the server's state machine, for the owner side only. */
function createFakeStorage() {
  const rows = new Map<string, StoredGrant>();
  const storage = {
    findSqlDatabaseByCreationKey: vi.fn(async (creationKey: string) =>
      creationKey === PRIMARY_VAULT_DATABASE_NAME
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
        rows.set(request.memberSubject, {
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
    listOwnedResourceGrants: vi.fn(async () => [...rows.values()].map((row) => ({ ...row }))),
    wrapResourceGrant: vi.fn(
      async (_kind: string, _resourceId: string, memberSubject: string, wrappedKey: string) => {
        const row = rows.get(memberSubject);
        if (!row) throw new Error("404 Not Found");
        if (row.state !== "keyed" && row.state !== "ready") throw new Error("409 Conflict");
        row.wrappedKey = wrappedKey;
        row.state = "ready";
      }
    ),
    revokeResourceGrant: vi.fn(
      async (_kind: string, _resourceId: string, memberSubject: string) => {
        rows.delete(memberSubject);
      }
    ),
    /** The member side of the flow: ticket 07 owns it. */
    submitMemberPublicKey(memberSubject: string, publicKey: string) {
      const row = rows.get(memberSubject);
      if (!row) throw new Error("404 Not Found");
      if (row.state !== "pending" && row.state !== "keyed") throw new Error("409 Conflict");
      row.publicKey = publicKey;
      row.state = "keyed";
    },
    claimGrant(memberSubject: string) {
      const row = rows.get(memberSubject);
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
        storage.wrapResourceGrant,
        storage.revokeResourceGrant,
      ])
        mock.mockClear();
    },
  };
  return storage;
}

function createFakeSdk(storage: ReturnType<typeof createFakeStorage>) {
  let current: Session = { status: "initializing", generation: 0, identity: OWNER_IDENTITY };
  const listeners = new Set<(session: Session) => void>();
  let detach: () => Promise<void> = async () => {};
  const attachments: { detach: ReturnType<typeof vi.fn> }[] = [];

  function publish(status: Session["status"]) {
    current = { status, generation: current.generation + 1, identity: OWNER_IDENTITY };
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
    attachFileSystem: vi.fn(),
    storage: () => storage,
    attachments,
  };

  return sdk;
}

const storage = createFakeStorage();
const sdk = createFakeSdk(storage);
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
  await vaultStateModule.createVault(password, "Shared vault");
  const active = vaultStateModule.vaultData;
  if (!active) throw new Error("Expected the vault to be unlocked");
  await active.vault.encryptAndStore(secureNote("Shared secret"));
  sdk.authenticate();
  await vi.waitFor(() => expect(sdk.attachSqlDatabase).toHaveBeenCalledTimes(2));
  return active.vault;
}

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

it("invites a member subject with a role and starts the grant pending with no key material", async () => {
  const password = "synthetic-invite-password";
  const vault = await startSharedVault(password);

  await application.inviteMember(MEMBER_SUBJECT, "read-write");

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

  await application.inviteMember("   ", "read-only");
  expect(application.memberError).toContain("member");
  expect(storage.putResourceGrant).not.toHaveBeenCalled();

  await application.inviteMember(OWNER_SUBJECT, "read-only");
  expect(application.memberError).toContain("own this vault");
  expect(storage.putResourceGrant).not.toHaveBeenCalled();

  await application.inviteMember(MEMBER_SUBJECT, "read-only");
  expect(application.memberError).toBeNull();
  await application.inviteMember(MEMBER_SUBJECT, "read-write");
  expect(application.memberError).toContain("Revoke");
  expect(storage.putResourceGrant).toHaveBeenCalledTimes(1);
});

it("shows the member list with role and state, and a keyed grant is visible to the owner", async () => {
  const password = "synthetic-member-list-password";
  await startSharedVault(password);
  await application.inviteMember(MEMBER_SUBJECT, "read-write");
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
  await application.inviteMember(MEMBER_SUBJECT, "read-write");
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

it("wraps again on later wakeups while the grant needs it and stops after the member claims", async () => {
  await startSharedVault("synthetic-rewrap-password");
  await application.inviteMember(MEMBER_SUBJECT, "read-write");
  const member = await createMemberIdentity();
  storage.submitMemberPublicKey(MEMBER_SUBJECT, member.publicKey);

  dispatchWake("focus");
  await vi.waitFor(() => expect(storage.wrapResourceGrant).toHaveBeenCalledTimes(1));

  dispatchVisibility();
  await vi.waitFor(() => expect(storage.listOwnedResourceGrants).toHaveBeenCalledTimes(4));
  expect(storage.wrapResourceGrant).toHaveBeenCalledTimes(2);

  storage.claimGrant(MEMBER_SUBJECT);
  dispatchWake("pageshow");
  await vi.waitFor(() => expect(application.members[0]?.state).toBe("claimed"));

  expect(storage.wrapResourceGrant).toHaveBeenCalledTimes(2);
  expect(application.memberError).toBeNull();
});

it("refuses to wrap a revoked grant and shows the revoked state", async () => {
  await startSharedVault("synthetic-revoked-password");
  await application.inviteMember(MEMBER_SUBJECT, "read-write");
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

it("revokes a pending, keyed, ready, or claimed grant", async () => {
  await startSharedVault("synthetic-revoke-states-password");
  const member = await createMemberIdentity();
  const pending = "pending@unified.localhost";
  const keyed = "keyed@unified.localhost";
  const ready = "ready@unified.localhost";
  const claimed = "claimed@unified.localhost";

  await application.inviteMember(pending, "read-only");
  expect(application.members.map((entry) => entry.state)).toEqual(["pending"]);
  await application.revokeMember(pending);

  await application.inviteMember(keyed, "read-only");
  storage.submitMemberPublicKey(keyed, member.publicKey);
  await vaultStateModule.lockVault();
  await application.refreshMembers();
  expect(application.members.map((entry) => entry.state)).toEqual(["keyed", "revoked"]);
  const [identity] = await listVaults();
  if (!identity) throw new Error("Expected the vault identity");
  await vaultStateModule.unlockExistingVault("synthetic-revoke-states-password", identity);
  await application.revokeMember(keyed);

  await application.inviteMember(ready, "read-only");
  storage.submitMemberPublicKey(ready, member.publicKey);
  dispatchWake("focus");
  await vi.waitFor(() => expect(storage.wrapResourceGrant).toHaveBeenCalledTimes(1));
  expect(application.members.map((entry) => entry.state)).toEqual(["revoked", "revoked", "ready"]);
  await application.revokeMember(ready);

  await application.inviteMember(claimed, "read-write");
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
  await application.inviteMember(MEMBER_SUBJECT, "read-only");
  const member = await createMemberIdentity();
  storage.submitMemberPublicKey(MEMBER_SUBJECT, member.publicKey);

  await vaultStateModule.lockVault();
  dispatchWake("focus");
  await vi.waitFor(() => expect(storage.listOwnedResourceGrants).toHaveBeenCalledTimes(3));

  expect(application.members).toEqual([
    { subject: MEMBER_SUBJECT, role: "read-only", state: "keyed" },
  ]);
  expect(storage.wrapResourceGrant).not.toHaveBeenCalled();
  expect(application.memberError).toBeNull();

  const [identity] = await listVaults();
  if (!identity) throw new Error("Expected the vault identity");
  await vaultStateModule.unlockExistingVault(password, identity);
  dispatchWake("pageshow");
  await vi.waitFor(() => expect(storage.wrapResourceGrant).toHaveBeenCalledTimes(1));
  expect(application.members[0]?.state).toBe("ready");
});
