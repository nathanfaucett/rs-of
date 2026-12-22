import { Database } from "@ofsdk/sql";
import { SyncClient } from "@ofsdk/storage-sync-client";

// Loaded by the test's empty browser profile. Uses only the public SQL sync contract.
export async function pullSecretEnvelopes(storageApiUrl: string, storeId: string, token: string) {
  const client = new SyncClient({ storageApiUrl, tokenProvider: () => token });
  const signal = AbortSignal.timeout(20_000);
  const session = await client.attachRevisionedPull({
    identity: {
      storeId,
      replicaId: crypto.randomUUID(),
      creationEpoch: 0n,
      schemaFingerprint: new Uint8Array(32),
    },
    signal,
  });
  try {
    const database = await Database.open(`replica-probe-${crypto.randomUUID()}`);
    try {
      await database.restoreHistory(
        {
          async send(bytes) {
            session.send(bytes);
          },
          receive: () => session.receive(),
          canApply: () => !signal.aborted && !session.failure,
        },
        signal,
        Uint8Array.of(1)
      );
      await session.waitForSnapshotRevision();
      const sql = database.client();
      try {
        return await sql.execute("SELECT id, ciphertext FROM secrets", ({ id, ciphertext }) => {
          if (id?.type !== "text" || ciphertext?.type !== "text") {
            throw new Error("Invalid Replica secret envelope");
          }
          return { id: id.value, ciphertext: ciphertext.value };
        });
      } finally {
        sql.close();
      }
    } finally {
      database.close();
    }
  } finally {
    session.close();
  }
}
