import { Database, JsSqlSyncTransport } from "@ofsdk/sql";
import { SyncClient } from "@ofsdk/storage-sync-client";
import { openSharedDatabase } from "$lib/vault/storage/migrate-to-shared";

export async function localRestoreState() {
  const database = await openSharedDatabase();
  try {
    return {
      pristine: await database.initialRestoreIsEligible(),
      bound: !!(await database.initialRestoreTag()),
    };
  } finally {
    database.close();
  }
}

export async function retainDroppedSchema() {
  const database = await openSharedDatabase();
  const client = database.client();
  try {
    await client.executeRaw("CREATE TABLE restore_probe (id INTEGER PRIMARY KEY)");
    await client.executeRaw("DROP TABLE restore_probe");
  } finally {
    client.close();
    database.close();
  }
}

export async function remoteRevision(storage: string, storeId: string, token: string) {
  const client = new SyncClient({ storageApiUrl: storage, tokenProvider: () => token });
  const snapshot = await Database.inMemory();
  try {
    const session = await client.attachRevisionedPull({
      identity: {
        storeId,
        replicaId: crypto.randomUUID(),
        creationEpoch: 0n,
        schemaFingerprint: new Uint8Array(32),
      },
      signal: AbortSignal.timeout(10_000),
    });
    try {
      await snapshot.synchronizeHistory(
        new JsSqlSyncTransport({
          send: async (bytes: Uint8Array) => session.send(bytes),
          receive: () => session.receive(),
        })
      );
      const revision = await session.waitForSnapshotRevision();
      return Array.from(revision, (byte) => byte.toString(16).padStart(2, "0")).join("");
    } finally {
      session.close();
    }
  } finally {
    snapshot.close();
  }
}
