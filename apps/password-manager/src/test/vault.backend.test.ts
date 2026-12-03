import "../../../../e2e/owners.browser";
import { createSqlNamedSync } from "@ofsdk/sync-sdk/browser";
import { expect, test } from "vitest";
import { backendURL, json, session } from "../../../../e2e/browser-session";
import { StorageClient } from "../../../../packages/storage-client/src/index";
import { vaultHistoryRecords } from "../lib/vault/history-records";
import { openSharedDatabase, SHARED_DB_NAME } from "../lib/vault/storage/shared-database";
import { validateVaultDatabase } from "../lib/vault/storage/validate-vault-database";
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
  const creationKey = `browser-vault-${crypto.randomUUID()}`;
  let sync: Awaited<ReturnType<typeof createSqlNamedSync>>["sync"];
  try {
    const item = await vault.encryptAndStore(secureNote(notes));
    const folder = await vault.createFolder("Private notes");
    await vault.saveLockSettings({ timeoutMinutes: 1 });
    const legacyTag = new TextEncoder().encode(
      JSON.stringify({
        namespace: JSON.stringify([context.issuer, context.storage, application, "old-user"]),
        id: crypto.randomUUID(),
        confirmationId: crypto.randomUUID(),
        verification: [],
      })
    );
    await database.replaceInitialRestoreTag(await database.initialRestoreTag(), legacyTag);
    const connect = () =>
      createSqlNamedSync(database, context, storage, {
        creationKey,
        databaseName: SHARED_DB_NAME,
        name: "Browser vault database",
        records: vaultHistoryRecords,
        validate: validateVaultDatabase,
      });
    sync = (await connect()).sync;
    if (!sync) throw new Error("Expected the named Storage database to connect");
    expect(await database.initialRestoreTag()).toEqual(legacyTag);
    const resource = await storage.findSqlDatabaseByCreationKey(creationKey);
    if (!resource) throw new Error("Expected the named Storage database");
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
      const initial = await remoteSecrets(resource.id);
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
        await sync.sync();
        try {
          expect(await remoteSecrets(resource.id)).toEqual(initial);
          await reopened.mutateItems({
            upsert: [{ ...item, folderId: folder.id, notes: changedNotes }],
          });
          await sync.sync();
          const changed = await remoteSecrets(resource.id);
          expect(changed).toHaveLength(1);
          expect(changed).not.toEqual(initial);
          await sync.close();
          sync = (await connect()).sync;
          if (!sync) throw new Error("Expected a name-based reconnect");
          await sync.sync();
          expect(await remoteSecrets(resource.id)).toEqual(changed);
          expect(await database.initialRestoreTag()).toEqual(legacyTag);
          await reopened.deleteSecret(item.id);
          await sync.sync();
          expect(await remoteSecrets(resource.id)).toEqual([]);
        } finally {
          await sync?.close();
        }
      } finally {
        await reopened.close();
      }
    } finally {
      await storage.deleteDatabase(resource.id);
    }
  } finally {
    await sync?.close();
    await vault.close();
    database.close();
  }
});
