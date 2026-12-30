import { assert, expect, it, vi } from "vitest";
import { clearStorage } from "../../test/utils";
import { VaultSession } from "./session";
import { decrypt, deriveKey, fromBase64 } from "./storage/crypto";

const store = vi.hoisted(() => {
  const state: { encrypted?: string } = {};
  vi.stubGlobal("updateAutofill", async (_revision: string, encrypted?: string) => {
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
    await session.setupMasterPassword("master-password");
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
    expect(await read("master-password")).toContain("first");
    await handle.encryptAndStore(JSON.stringify({ ...item, secret: "second" }));
    await expect.poll(() => store.encrypted).toBeTruthy();
    expect(await read("master-password")).toContain("second");
    await session.changeMasterPassword("master-password", "replacement-password");
    await expect(read("master-password")).rejects.toThrow();
    expect(await read("replacement-password")).toContain("second");
    await handle.deleteSecret(item.id);
    await expect.poll(() => store.encrypted).toBeTruthy();
    expect(await read("replacement-password")).toBe("[]");
    await session.setAccountScope("another-account");
    expect(store.encrypted).toBeUndefined();
  } finally {
    session.dispose();
    await clearStorage();
  }
}, 60000);
