import { assert, expect, it, vi } from "vitest";
import { openSyncDatabase } from "$lib/auth/sync-databases";
import { clearStorage, secureNote } from "../../test/utils";
import { VaultSession } from "./session";
import { decrypt, deriveKey, fromBase64 } from "./storage/crypto";
import { openVaultDatabase } from "./storage/shared-database";
import { vaultHistoryRecords } from "./storage/vault-format";

const store = vi.hoisted(() => {
  const state: { encrypted?: string; fail?: boolean } = {};
  vi.stubGlobal("updateAutofill", async (_revision: string, encrypted?: string) => {
    if (state.fail) throw new Error("Snapshot unavailable");
    state.encrypted = encrypted;
  });
  return state;
});

async function read(password: string) {
  const data = JSON.parse(store.encrypted ?? "{}");
  return decrypt(
    await deriveKey(password, fromBase64(data.salt)),
    data.ciphertext,
    data.nonce,
    new TextEncoder().encode("password-manager/autofill")
  );
}

it("replaces mobile logins after edits, password changes and deletion and clears on account change", async () => {
  const session = new VaultSession();
  try {
    await session.setupMasterPassword("synthetic-mobile-master");
    await session.createVault("Mobile");
    const handle = session.handle();
    assert(handle);
    const now = new Date().toISOString();
    const item = {
      id: crypto.randomUUID(),
      kind: "login",
      name: "Website",
      username: "alice",
      secret: "first",
      createdAt: now,
      updatedAt: now,
      uris: [{ uri: "https://example.org/login" }],
    };
    await handle.encryptAndStore(JSON.stringify(item));
    await expect.poll(() => store.encrypted).toBeTruthy();
    expect(await read("synthetic-mobile-master")).toContain("first");
    await handle.encryptAndStore(JSON.stringify({ ...item, secret: "second" }));
    await expect.poll(() => store.encrypted).toBeTruthy();
    expect(await read("synthetic-mobile-master")).toContain("second");
    await session.changeMasterPassword("synthetic-mobile-master", "synthetic-replacement-master");
    await expect.poll(() => store.encrypted).toBeTruthy();
    await expect(read("synthetic-mobile-master")).rejects.toThrow();
    expect(await read("synthetic-replacement-master")).toContain("second");
    await handle.deleteSecret(item.id);
    await expect.poll(() => store.encrypted).toBeTruthy();
    expect(await read("synthetic-replacement-master")).toBe("[]");
    await session.setAccountScope("account");
    expect(store.encrypted).toBeTruthy();
    await session.setAccountScope("another-account");
    expect(store.encrypted).toBeUndefined();
  } finally {
    session.dispose();
    await clearStorage();
  }
}, 60000);

it("opens a vault when the mobile snapshot cannot be saved", async () => {
  const session = new VaultSession();
  store.fail = true;
  try {
    await session.setupMasterPassword("synthetic-mobile-master");
    const opened = await session.createVault("Mobile");
    expect(opened.unlocked).not.toBeNull();
  } finally {
    store.fail = false;
    session.dispose();
    await clearStorage();
  }
}, 60000);

it("keeps mobile logins after sync without changes and clears them before a remote change", async () => {
  const session = new VaultSession();
  try {
    await session.setupMasterPassword("synthetic-mobile-master");
    await session.createVault("Mobile");
    const handle = session.handle();
    assert(handle);
    const stale = await openVaultDatabase(handle.databaseName);
    const copy = await stale.stageHistory(stale, vaultHistoryRecords);
    await handle.encryptAndStore(secureNote("Local"));
    await expect.poll(() => store.encrypted).toBeTruthy();
    const storage = await openSyncDatabase(handle.databaseName);
    try {
      await storage.validate(storage.database);
      expect(store.encrypted).toBeTruthy();
      // The remote copy lacks the local edit, so the merge changes nothing here.
      await storage.validate(copy);
      expect(store.encrypted).toBeTruthy();
      const remote = copy.client();
      await remote.executeRaw(
        `INSERT INTO secrets VALUES ('remote', '${handle.id}', '${"A".repeat(24)}', '${"A".repeat(16)}', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')`
      );
      remote.close();
      await storage.validate(copy);
      expect(store.encrypted).toBeUndefined();
    } finally {
      copy.close();
      stale.close();
      storage.database.close();
    }
  } finally {
    session.dispose();
    await clearStorage();
  }
}, 60000);
