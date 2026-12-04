import { createBrowserApplicationSdk } from "@ofsdk/sdk";
import { expect, test } from "vitest";
import { backendURL, json, session } from "../../../../e2e/browser-session";
import { vaultHistoryRecords } from "../lib/vault/history-records";
import { openSharedDatabase, SHARED_DB_NAME } from "../lib/vault/storage/shared-database";
import { validateVaultDatabase } from "../lib/vault/storage/validate-vault-database";
import { createVault, unlockVault } from "../lib/vault/vault";
import { secureNote } from "./utils";

async function signIn() {
  const {
    VITE_E2E_CLIENT_ID: clientId,
    VITE_E2E_APPLICATION_URI: applicationUri,
    VITE_E2E_REDIRECT_URI: redirectUri,
  } = import.meta.env;
  const sdk = await createBrowserApplicationSdk({
    nodeOrigin: backendURL,
    idpBaseUrl: `${backendURL}/idp`,
    storageBaseUrl: `${backendURL}/storage`,
    clientId,
    applicationUri,
    redirectUri,
    name: "Password Manager",
  });
  const authorization = (await sdk.getAuthorizationUrl()).searchParams;
  const { access_token } = await session();
  const headers = { Authorization: `Bearer ${access_token}`, "Content-Type": "application/json" };
  const scope = authorization.get("scope");
  await json(
    await fetch(`${backendURL}/idp/oauth2/auth/approve-for-user`, {
      method: "POST",
      headers,
      body: JSON.stringify({ client_id: clientId, redirect_uri: redirectUri, scope }),
    })
  );
  const grant = await json<{ code: string; state: string }>(
    await fetch(`${backendURL}/idp/oauth2/auth`, {
      method: "POST",
      headers,
      body: JSON.stringify(Object.fromEntries(authorization)),
    })
  );
  const callback = new URL(redirectUri);
  callback.search = new URLSearchParams(grant).toString();
  await sdk.handleSigninCallback(callback);
  return sdk;
}

test("attached vault writes and deletes ciphertext in real Storage", async () => {
  Object.defineProperty(navigator, "locks", { configurable: true, value: undefined });
  const sdk = await signIn();
  const storage = sdk.storage();
  const database = await openSharedDatabase();
  const password = "synthetic-browser-vault-password";
  const notes = "Synthetic private note";
  const changedNotes = "Changed synthetic private note";
  const vault = await createVault(password, "Browser vault");
  const attachment = sdk.attachSqlDatabase({
    database,
    name: SHARED_DB_NAME,
    records: vaultHistoryRecords,
    validate: validateVaultDatabase,
  });
  try {
    const item = await vault.encryptAndStore(secureNote(notes));
    const folder = await vault.createFolder("Private notes");
    await vault.saveLockSettings({ timeoutMinutes: 1 });

    const remoteSecrets = async () => {
      const resource = (await storage.listDatabases()).find(({ name }) => name === SHARED_DB_NAME);
      if (!resource) return;
      const result = await storage.executeSql(
        resource.id,
        { statements: [{ sql: "SELECT ciphertext, nonce FROM secrets", params: [] }] },
        ["read"]
      );
      const encoded = JSON.stringify(result);
      for (const plaintext of [password, notes, changedNotes])
        expect(encoded).not.toContain(plaintext);
      return result.results[0]?.rows;
    };
    await expect.poll(remoteSecrets, { timeout: 20_000 }).toEqual([
      [
        { type: "text", value: expect.stringMatching(/^[A-Za-z0-9+/]+=*$/) },
        { type: "text", value: expect.stringMatching(/^[A-Za-z0-9+/]{16}$/) },
      ],
    ]);
    const initial = await remoteSecrets();
    await vault.close();
    await expect(unlockVault("wrong-password", vault.id)).rejects.toThrow("Wrong password");
    const reopened = await unlockVault(password, vault.id);
    try {
      expect(await reopened.loadLockSettings()).toEqual({ timeoutMinutes: 1 });
      expect(await reopened.readItems()).toEqual({ folders: [folder], items: [item] });
      await reopened.mutateItems({
        upsert: [{ ...item, folderId: folder.id, notes: changedNotes }],
      });
      await expect
        .poll(async () => JSON.stringify(await remoteSecrets()), { timeout: 20_000 })
        .not.toBe(JSON.stringify(initial));
      await reopened.deleteSecret(item.id);
      await expect.poll(remoteSecrets, { timeout: 20_000 }).toEqual([]);
    } finally {
      await reopened.close();
    }
  } finally {
    await attachment.detach();
    await sdk.signout();
    await vault.close();
    database.close();
  }
});
