import type { ApplicationSdk } from "./index.js";

const maxBytes = 60 * 1024;
const minBytes = 12 + 16; // AES-GCM nonce and tag

function clientParam(id: string) {
  if (!/^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/.test(id))
    throw new Error("Invalid ChainTrust backup client ID");
  return { type: "text" as const, value: id };
}

function validLength(length: number) {
  return length >= minBytes && length <= maxBytes;
}

/** Opens an opt-in carrier for sealed backups in the current signed-in namespace.
 * Never call this from the direct sync lifecycle. Consent is not stored.
 */
export function openChainTrustBackup(sdk: Pick<ApplicationSdk, "storage">, consent: boolean) {
  if (consent !== true) throw new Error("ChainTrust backup requires consent");
  const storage = sdk.storage();
  return Object.freeze({
    /** Writes only a sealed snapshot and returns the database ID for recovery. */
    async upload(clientId: string, sealed: Uint8Array, signal?: AbortSignal) {
      const client = clientParam(clientId);
      if (!validLength(sealed.length)) throw new Error("Invalid ChainTrust backup size");
      const bytes = Array.from(sealed);
      const database = await storage.ensureDatabase(
        { creationKey: `chain-trust-backup:${clientId}` },
        signal
      );
      await storage.executeSql(
        database.id,
        {
          statements: [
            {
              sql: "CREATE TABLE IF NOT EXISTS chain_trust_backup (id TEXT PRIMARY KEY, sealed BLOB NOT NULL)",
              params: [],
            },
            {
              sql: "INSERT INTO chain_trust_backup (id, sealed) VALUES ($1, $2) ON CONFLICT (id) DO UPDATE SET sealed = EXCLUDED.sealed",
              params: [client, { type: "blob", value: bytes }],
            },
          ],
        },
        ["write"],
        signal
      );
      return database.id;
    },
    /** Reads one opaque copy. Authenticate it locally before using it. */
    async download(databaseId: string, clientId: string, signal?: AbortSignal) {
      const response = await storage.executeSql(
        databaseId,
        {
          statements: [
            {
              sql: "SELECT sealed FROM chain_trust_backup WHERE id = $1",
              params: [clientParam(clientId)],
            },
          ],
        },
        ["read"],
        signal
      );
      const rows = response.results[0]?.rows;
      const sealed = rows?.[0]?.[0];
      if (
        rows?.length !== 1 ||
        sealed?.type !== "blob" ||
        !Array.isArray(sealed.value) ||
        !validLength(sealed.value.length) ||
        sealed.value.some(
          (byte: unknown) =>
            typeof byte !== "number" || !Number.isInteger(byte) || byte < 0 || byte > 255
        )
      )
        throw new Error("ChainTrust backup is missing or invalid");
      return Uint8Array.from(sealed.value);
    },
  });
}
