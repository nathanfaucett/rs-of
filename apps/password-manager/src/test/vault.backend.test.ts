import "../../../../e2e/owners.browser";
import { activateSqlSync, createSqlFirstUpload, readSqlSyncBinding } from "@ofsdk/sync-sdk/browser";
import { expect, test } from "vitest";
import { backendURL, json, session } from "../../../../e2e/browser-session";
import { StorageClient } from "../../../../packages/storage-client/src/index";
import { openSharedDatabase, SHARED_DB_NAME } from "../lib/vault/storage/shared-database";
import { createVault, unlockVault } from "../lib/vault/vault";
import { secureNote } from "./utils";

test("guarded vault upload and established CRUD reach real Storage", async () => {
  const login = await session();
  const { sub } = await json<{ sub: string }>(
    await fetch(`${backendURL}/idp/userinfo`, {
      headers: { Authorization: `Bearer ${login.access_token}` },
    })
  );
  const { VITE_E2E_APPLICATION_URI: application } = import.meta.env;
  const context = {
    issuer: `${backendURL}/idp`,
    storage: `${backendURL}/storage`,
    application,
    subject: sub,
    clientId: "01a22309-c40d-7a69-be00-aafa0eda997c",
    loginState: crypto.randomUUID(),
    checkActive: () => true,
  };
  const storage = new StorageClient({
    idpBaseUrl: context.issuer,
    storageBaseUrl: context.storage,
    clientId: context.clientId,
    bearerToken: () => login.access_token,
  });
  const database = await openSharedDatabase();
  const password = "synthetic-browser-vault-password";
  const notes = "Synthetic private note";
  const changedNotes = "Changed synthetic private note";
  const vault = await createVault(password, "Browser vault");
  const upload = createSqlFirstUpload(context, storage, {
    databaseName: SHARED_DB_NAME,
    creationKey: `browser-vault-${crypto.randomUUID()}`,
    name: "Browser vault database",
  });
  try {
    const item = await vault.encryptAndStore(secureNote(notes));
    const folder = await vault.createFolder("Private notes");
    await vault.saveLockSettings({ timeoutMinutes: 1 });
    await upload.approve(database);
    const binding = await readSqlSyncBinding(database);
    if (!binding) throw new Error("Expected a verified binding");
    async function remoteSecrets(id: string) {
      const remote = await storage.executeSql(
        id,
        { statements: [{ sql: "SELECT ciphertext, nonce FROM secrets", params: [] }] },
        ["read"]
      );
      const encoded = JSON.stringify(remote);
      for (const plaintext of [password, notes, changedNotes])
        expect(encoded).not.toContain(plaintext);
      return remote.results[0]?.rows;
    }
    try {
      const initial = await remoteSecrets(binding.id);
      expect(initial).toEqual([
        [
          { type: "text", value: expect.stringMatching(/^[A-Za-z0-9+/]+=*$/) },
          { type: "text", value: expect.stringMatching(/^[A-Za-z0-9+/]{16}$/) },
        ],
      ]);
      await vault.close();
      await expect(unlockVault("wrong-password", vault.id)).rejects.toThrow("Wrong password");
      const reopened = await unlockVault(password, vault.id);
      try {
        expect(await reopened.loadLockSettings()).toEqual({ timeoutMinutes: 1 });
        expect(await reopened.readItems()).toEqual({ folders: [folder], items: [item] });
        const sync = await activateSqlSync(database, context, storage);
        try {
          await sync.sync();
          expect(await remoteSecrets(binding.id)).toEqual(initial);
          await reopened.mutateItems({
            upsert: [{ ...item, folderId: folder.id, notes: changedNotes }],
          });
          await sync.sync();
          const changed = await remoteSecrets(binding.id);
          expect(changed).toHaveLength(1);
          expect(changed).not.toEqual(initial);
          await sync.sync();
          expect(await remoteSecrets(binding.id)).toEqual(changed);
          await reopened.deleteSecret(item.id);
          await sync.sync();
          expect(await remoteSecrets(binding.id)).toEqual([]);
        } finally {
          await sync.close();
        }
      } finally {
        await reopened.close();
      }
    } finally {
      await storage.deleteDatabase(binding.id);
    }
  } finally {
    await vault.close();
    database.close();
  }
});
