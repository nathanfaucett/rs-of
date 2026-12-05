import type { Row, Transaction } from "@ofsdk/sql";
import * as v from "valibot";
import { type Folder, FolderSchema, validateItemSnapshot } from "./folder";
import { decryptLockSettings, encryptLockSettings } from "./lock";
import { type Secret, SecretSchema } from "./secrets/secret";
import {
  type AccountKeyEnvelope,
  type AsymmetricKeyEnvelope,
  createAuthentication,
  decrypt,
  deriveKey,
  encrypt,
  fromBase64,
  generateAccountAsymmetricKeyPair,
  generateAccountKeyEnvelope,
  PBKDF2_ITERATIONS,
  parseAccountKeyEnvelope,
  rewrapAccountKeyEnvelope,
  toBase64,
  unwrapAccountKey,
  validateAccountKeyPair,
  verifyAuthentication,
} from "./storage/crypto";
import { openSharedDatabase } from "./storage/shared-database";
import type { VaultIdentity } from "./storage/VaultRegistry";
import {
  dbParam,
  dbParams,
  parseText,
  parseVaultRow,
  sharedEncryptedRows,
  VAULT_SCHEMA,
} from "./storage/vault-format";

export const BACKUP_MAX_BYTES = 16 * 1024 * 1024;
const MAX_RECORDS = 10_000;
const FORMAT = "password-manager/encrypted-backup";
const invalid = () =>
  new Error(
    "Invalid or unsupported encrypted backup. Keep the original file and source vault. Use a complete supported backup within the 16 MiB / 10,000 record limit."
  );
const text = v.pipe(v.string(), v.minLength(1));
const date = v.pipe(v.string(), v.isoTimestamp());
const uuid = v.pipe(v.string(), v.uuid());
const metaSchema = v.strictObject({
  id: uuid,
  salt: text,
  iv: text,
  createdAt: date,
});
const recordSchema = v.strictObject({
  id: uuid,
  ciphertext: text,
  nonce: text,
  createdAt: date,
  updatedAt: date,
});
const payloadSchema = v.strictObject({
  folders: v.pipe(v.array(recordSchema), v.maxLength(MAX_RECORDS)),
  lockSettings: v.optional(v.nullable(text)),
  itemFormat: v.literal(3),
  meta: metaSchema,
  authentication: text,
  name: v.pipe(
    text,
    v.check((name) => !!name.trim())
  ),
  secrets: v.pipe(v.array(recordSchema), v.maxLength(MAX_RECORDS)),
});
type BackupPayload = v.InferOutput<typeof payloadSchema>;
const kdfSchema = v.strictObject({
  name: v.literal("PBKDF2"),
  hash: v.literal("SHA-512"),
  iterations: v.literal(PBKDF2_ITERATIONS),
  salt: text,
});
const legacyEnvelopeSchema = v.strictObject({
  format: v.literal(FORMAT),
  version: v.literal(4),
  kdf: kdfSchema,
  cipher: v.literal("AES-256-GCM"),
  nonce: text,
  ciphertext: text,
});
const currentEnvelopeSchema = v.strictObject({
  format: v.literal(FORMAT),
  version: v.literal(5),
  kdf: kdfSchema,
  cipher: v.literal("AES-256-GCM"),
  accountKeyEnvelope: v.unknown(),
  nonce: text,
  ciphertext: text,
});

function bytes(value: string, length?: number): ArrayBuffer {
  const decoded = fromBase64(value);
  if (toBase64(decoded) !== value || (length !== undefined && decoded.byteLength !== length))
    throw invalid();
  return decoded;
}

export function backupAdditionalData(
  salt: string,
  version: number,
  accountKeyEnvelope?: AccountKeyEnvelope
): Uint8Array<ArrayBuffer> {
  return new TextEncoder().encode(
    JSON.stringify([
      FORMAT,
      version,
      "PBKDF2",
      "SHA-512",
      PBKDF2_ITERATIONS,
      salt,
      "AES-256-GCM",
      ...(accountKeyEnvelope
        ? [
            [
              accountKeyEnvelope.version,
              accountKeyEnvelope.kdf.algorithm,
              accountKeyEnvelope.kdf.iterations,
              accountKeyEnvelope.kdf.salt,
              accountKeyEnvelope.wrappedAccountKey.ciphertext,
              accountKeyEnvelope.wrappedAccountKey.nonce,
              ...(accountKeyEnvelope.context
                ? [
                    [
                      accountKeyEnvelope.context.id,
                      accountKeyEnvelope.context.salt,
                      accountKeyEnvelope.context.iv,
                      accountKeyEnvelope.context.createdAt,
                    ],
                  ]
                : []),
              ...(accountKeyEnvelope.asymmetricKeys
                ? [
                    [
                      accountKeyEnvelope.asymmetricKeys.publicKey,
                      accountKeyEnvelope.asymmetricKeys.encryptedPrivateKey.ciphertext,
                      accountKeyEnvelope.asymmetricKeys.encryptedPrivateKey.nonce,
                    ],
                  ]
                : []),
            ],
          ]
        : []),
    ])
  );
}

function sameAccountKeyEnvelope(left: AccountKeyEnvelope, right: AccountKeyEnvelope): boolean {
  const leftAsymmetric = left.asymmetricKeys;
  const rightAsymmetric = right.asymmetricKeys;
  const sameAsymmetricKeys =
    leftAsymmetric === undefined || rightAsymmetric === undefined
      ? leftAsymmetric === rightAsymmetric
      : leftAsymmetric.publicKey === rightAsymmetric.publicKey &&
        leftAsymmetric.encryptedPrivateKey.ciphertext ===
          rightAsymmetric.encryptedPrivateKey.ciphertext &&
        leftAsymmetric.encryptedPrivateKey.nonce === rightAsymmetric.encryptedPrivateKey.nonce;
  const sameContext =
    left.context === undefined || right.context === undefined
      ? left.context === right.context
      : left.context.id === right.context.id &&
        left.context.salt === right.context.salt &&
        left.context.iv === right.context.iv &&
        left.context.createdAt === right.context.createdAt;
  return (
    sameContext &&
    left.version === right.version &&
    left.kdf.algorithm === right.kdf.algorithm &&
    left.kdf.iterations === right.kdf.iterations &&
    left.kdf.salt === right.kdf.salt &&
    left.wrappedAccountKey.ciphertext === right.wrappedAccountKey.ciphertext &&
    left.wrappedAccountKey.nonce === right.wrappedAccountKey.nonce &&
    sameAsymmetricKeys
  );
}

async function validatePayload(
  key: CryptoKey,
  input: unknown,
  wrappingKey?: CryptoKey,
  expectedAccountKeyEnvelope?: AccountKeyEnvelope
): Promise<BackupPayload> {
  const payload = v.parse(payloadSchema, input);
  bytes(payload.meta.salt, 16);
  bytes(payload.meta.iv, 12);
  if (wrappingKey) {
    const authenticatedName = await verifyAuthentication(
      wrappingKey,
      payload.meta,
      payload.authentication
    );
    if (authenticatedName !== payload.name) throw invalid();
  }
  if (expectedAccountKeyEnvelope) {
    const proof = JSON.parse(payload.authentication);
    const embedded = parseAccountKeyEnvelope(
      proof?.accountKeyEnvelope,
      payload.meta.salt,
      payload.meta
    );
    if (!embedded || !sameAccountKeyEnvelope(embedded, expectedAccountKeyEnvelope)) throw invalid();
    if (expectedAccountKeyEnvelope.asymmetricKeys) {
      await validateAccountKeyPair(key, expectedAccountKeyEnvelope, payload.meta);
    }
  }
  await decryptLockSettings(key, payload.meta.id, payload.lockSettings ?? null);
  const folders: Folder[] = [];
  for (const record of payload.folders) {
    bytes(record.nonce, 12);
    bytes(record.ciphertext);
    const folder = v.parse(
      FolderSchema,
      JSON.parse(await decrypt(key, record.ciphertext, record.nonce))
    );
    if (folder.id !== record.id) throw invalid();
    folders.push(folder);
  }
  const items: Secret[] = [];
  const ids = new Set<string>();
  for (const record of payload.secrets) {
    if (ids.has(record.id)) throw invalid();
    ids.add(record.id);
    bytes(record.nonce, 12);
    bytes(record.ciphertext);
    const plaintext = await decrypt(key, record.ciphertext, record.nonce);
    const logical = v.parse(SecretSchema, JSON.parse(plaintext));
    if (logical.id !== record.id) throw invalid();
    items.push(logical);
  }
  const folderIds = new Set(folders.map((folder) => folder.id));
  const visibleItems = items.map((item) =>
    item.folderId != null && !folderIds.has(item.folderId) ? { ...item, folderId: null } : item
  );
  validateItemSnapshot({ items: visibleItems, folders });
  return payload;
}

export async function encodeBackup(key: CryptoKey, input: BackupPayload): Promise<string> {
  try {
    const payload = v.parse(payloadSchema, input);
    const proof = JSON.parse(payload.authentication);
    const accountKeyEnvelope = parseAccountKeyEnvelope(
      proof?.accountKeyEnvelope,
      payload.meta.salt,
      payload.meta
    );
    if (!accountKeyEnvelope) throw invalid();
    const validated = await validatePayload(key, payload, undefined, accountKeyEnvelope);
    const version = 5;
    const encrypted = await encrypt(
      key,
      JSON.stringify(validated),
      backupAdditionalData(payload.meta.salt, version, accountKeyEnvelope)
    );
    const backup = JSON.stringify({
      format: FORMAT,
      version,
      kdf: {
        name: "PBKDF2",
        hash: "SHA-512",
        iterations: PBKDF2_ITERATIONS,
        salt: payload.meta.salt,
      },
      cipher: "AES-256-GCM",
      accountKeyEnvelope,
      ...encrypted,
    });
    if (new TextEncoder().encode(backup).byteLength > BACKUP_MAX_BYTES) throw invalid();
    return backup;
  } catch {
    throw new Error(
      "Cannot create a complete encrypted backup. Check the vault records and the 16 MiB / 10,000 record limit. No source data was changed."
    );
  }
}

async function migrateLegacyPayload(
  wrappingKey: CryptoKey,
  payload: BackupPayload
): Promise<{ accountKey: CryptoKey; payload: BackupPayload }> {
  const proof = JSON.parse(payload.authentication) as {
    accountKeyEnvelope?: unknown;
    [key: string]: unknown;
  };
  const existingEnvelope = parseAccountKeyEnvelope(
    proof.accountKeyEnvelope,
    payload.meta.salt,
    payload.meta
  );
  let accountKeyEnvelope: AccountKeyEnvelope;
  let accountKey: CryptoKey;
  if (existingEnvelope) {
    accountKey = await unwrapAccountKey(wrappingKey, existingEnvelope, payload.meta);
    let replacementAsymmetricKeys: AsymmetricKeyEnvelope | undefined;
    if (existingEnvelope.asymmetricKeys) {
      await validateAccountKeyPair(accountKey, existingEnvelope, payload.meta);
    } else {
      replacementAsymmetricKeys = (await generateAccountAsymmetricKeyPair(accountKey, payload.meta))
        .envelope;
    }
    accountKeyEnvelope = await rewrapAccountKeyEnvelope(
      wrappingKey,
      wrappingKey,
      accountKey,
      existingEnvelope,
      payload.meta,
      replacementAsymmetricKeys
    );
  } else {
    const generated = await generateAccountKeyEnvelope(wrappingKey, payload.meta);
    accountKey = generated.accountKey;
    const asymmetric = await generateAccountAsymmetricKeyPair(accountKey, payload.meta);
    accountKeyEnvelope = { ...generated.envelope, asymmetricKeys: asymmetric.envelope };
  }
  const secrets = await Promise.all(
    payload.secrets.map(async (record) => ({
      ...record,
      ...(await encrypt(accountKey, await decrypt(wrappingKey, record.ciphertext, record.nonce))),
    }))
  );
  const folders = await Promise.all(
    payload.folders.map(async (record) => ({
      ...record,
      ...(await encrypt(accountKey, await decrypt(wrappingKey, record.ciphertext, record.nonce))),
    }))
  );
  const migratedLockSettings =
    payload.lockSettings == null
      ? payload.lockSettings
      : await encryptLockSettings(
          accountKey,
          payload.meta.id,
          await decryptLockSettings(wrappingKey, payload.meta.id, payload.lockSettings)
        );
  const migrated: BackupPayload = {
    ...payload,
    authentication: await createAuthentication(
      wrappingKey,
      payload.meta,
      payload.name,
      accountKeyEnvelope
    ),
    secrets,
    folders,
    ...(payload.lockSettings === undefined ? {} : { lockSettings: migratedLockSettings }),
  };
  return {
    accountKey,
    payload: await validatePayload(accountKey, migrated, wrappingKey, accountKeyEnvelope),
  };
}

export interface BackupRestore {
  readonly id: string;
  readonly label: "Encrypted vault";
  readonly recordCount: number;
  restore(): Promise<VaultIdentity>;
}

class UnsupportedBackupError extends Error {
  constructor() {
    super(
      "Unsupported encrypted backup format. Keep the original file and use the Password Manager version that created it; the current app does not import formats older than v4."
    );
  }
}

export async function prepareBackupRestore(
  password: string,
  backup: string
): Promise<BackupRestore> {
  if (new TextEncoder().encode(backup).byteLength > BACKUP_MAX_BYTES) throw invalid();
  let serialized: unknown;
  try {
    serialized = JSON.parse(backup);
  } catch {
    throw invalid();
  }
  if (
    serialized &&
    typeof serialized === "object" &&
    "format" in serialized &&
    serialized.format === FORMAT &&
    (!("version" in serialized) || (serialized.version !== 4 && serialized.version !== 5))
  ) {
    throw new UnsupportedBackupError();
  }

  let key: CryptoKey;
  let payload: BackupPayload;
  try {
    if (!serialized || typeof serialized !== "object" || !("version" in serialized)) {
      throw invalid();
    }
    if (serialized.version === 4) {
      const envelope = v.parse(legacyEnvelopeSchema, serialized);
      const salt = bytes(envelope.kdf.salt, 16);
      bytes(envelope.nonce, 12);
      bytes(envelope.ciphertext);
      const wrappingKey = await deriveKey(password, salt);
      const plaintext = await decrypt(
        wrappingKey,
        envelope.ciphertext,
        envelope.nonce,
        backupAdditionalData(envelope.kdf.salt, envelope.version)
      );
      const input: unknown = JSON.parse(plaintext);
      if (input && typeof input === "object" && "itemFormat" in input && input.itemFormat !== 3) {
        throw new UnsupportedBackupError();
      }
      const legacyPayload = await validatePayload(wrappingKey, input, wrappingKey);
      if (legacyPayload.meta.salt !== envelope.kdf.salt) throw invalid();
      const migrated = await migrateLegacyPayload(wrappingKey, legacyPayload);
      key = migrated.accountKey;
      payload = migrated.payload;
    } else {
      const envelope = v.parse(currentEnvelopeSchema, serialized);
      const salt = bytes(envelope.kdf.salt, 16);
      bytes(envelope.nonce, 12);
      bytes(envelope.ciphertext);
      const wrappingKey = await deriveKey(password, salt);
      const accountKeyEnvelope = parseAccountKeyEnvelope(
        envelope.accountKeyEnvelope,
        envelope.kdf.salt
      );
      if (!accountKeyEnvelope) throw invalid();
      key = await unwrapAccountKey(wrappingKey, accountKeyEnvelope);
      const plaintext = await decrypt(
        key,
        envelope.ciphertext,
        envelope.nonce,
        backupAdditionalData(envelope.kdf.salt, envelope.version, accountKeyEnvelope)
      );
      const input: unknown = JSON.parse(plaintext);
      if (input && typeof input === "object" && "itemFormat" in input && input.itemFormat !== 3) {
        throw new UnsupportedBackupError();
      }
      payload = await validatePayload(key, input, wrappingKey, accountKeyEnvelope);
      if (payload.meta.salt !== envelope.kdf.salt) throw invalid();
      if (accountKeyEnvelope.version === 1 || accountKeyEnvelope.asymmetricKeys === undefined) {
        let replacementAsymmetricKeys: AsymmetricKeyEnvelope | undefined;
        if (!accountKeyEnvelope.asymmetricKeys) {
          replacementAsymmetricKeys = (await generateAccountAsymmetricKeyPair(key, payload.meta))
            .envelope;
        }
        const upgradedEnvelope = await rewrapAccountKeyEnvelope(
          wrappingKey,
          wrappingKey,
          key,
          accountKeyEnvelope,
          payload.meta,
          replacementAsymmetricKeys
        );
        payload = {
          ...payload,
          authentication: await createAuthentication(
            wrappingKey,
            payload.meta,
            payload.name,
            upgradedEnvelope
          ),
        };
        payload = await validatePayload(key, payload, wrappingKey, upgradedEnvelope);
      }
    }
  } catch (cause) {
    if (cause instanceof UnsupportedBackupError) throw cause;
    throw new Error(
      "Wrong password or invalid encrypted backup. Check the password, complete file, supported version, and 16 MiB / 10,000 record limit. Nothing was restored."
    );
  }
  let busy = false;
  return Object.freeze({
    id: payload.meta.id,
    label: "Encrypted vault",
    recordCount: payload.secrets.length,
    async restore() {
      if (busy) throw new Error("Restore is already running. Check the selector before retrying.");
      busy = true;
      try {
        const identity: VaultIdentity = {
          id: payload.meta.id,
          label: "Encrypted vault",
          status: "ready",
        };
        await stageVault(identity.id, key, payload);
        return identity;
      } finally {
        busy = false;
      }
    },
  });
}

async function verifySharedDb(
  vaultId: string,
  key: CryptoKey,
  payload: BackupPayload,
  client: Transaction
): Promise<void> {
  // Verify vault metadata
  const vaultResults = await client.execute(
    `SELECT id, salt, iv, created_at, authentication, status FROM vaults WHERE id = ?`,
    (row: Row) => parseVaultRow(row),
    [dbParam(vaultId)]
  );
  const vault = vaultResults[0];
  if (!vault) throw invalid();

  const expectedVault = [
    payload.meta.id,
    payload.meta.salt,
    payload.meta.iv,
    payload.meta.createdAt,
    payload.authentication,
  ];
  const actualVault = [vault.id, vault.salt, vault.iv, vault.createdAt, vault.authentication ?? ""];
  if (JSON.stringify(actualVault) !== JSON.stringify(expectedVault)) throw invalid();

  // Verify secrets
  const secretsResults = await client.execute(
    `SELECT id, vault_id, ciphertext, nonce, created_at, updated_at FROM secrets WHERE vault_id = ? ORDER BY id`,
    sharedEncryptedRows.parseItemRow,
    [dbParam(vaultId)]
  );
  const expectedRecords = [...payload.secrets]
    .sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0))
    .map((record) => ({
      id: record.id,
      vaultId,
      ciphertext: record.ciphertext,
      nonce: record.nonce,
      createdAt: record.createdAt,
      updatedAt: record.updatedAt,
    }));
  const actualSecrets = secretsResults.map((s) => ({
    id: s.id,
    vaultId: s.vaultId,
    ciphertext: s.ciphertext,
    nonce: s.nonce,
    createdAt: s.createdAt,
    updatedAt: s.updatedAt,
  }));
  if (JSON.stringify(actualSecrets) !== JSON.stringify(expectedRecords)) throw invalid();

  // Verify folders
  const foldersResults = await client.execute(
    `SELECT id, vault_id, ciphertext, nonce, created_at, updated_at FROM folders WHERE vault_id = ? ORDER BY id`,
    sharedEncryptedRows.parseItemRow,
    [dbParam(vaultId)]
  );
  const expectedFolders = [...payload.folders]
    .sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0))
    .map((record) => ({
      id: record.id,
      vaultId,
      ciphertext: record.ciphertext,
      nonce: record.nonce,
      createdAt: record.createdAt,
      updatedAt: record.updatedAt,
    }));
  const actualFolders = foldersResults.map((f) => ({
    id: f.id,
    vaultId: f.vaultId,
    ciphertext: f.ciphertext,
    nonce: f.nonce,
    createdAt: f.createdAt,
    updatedAt: f.updatedAt,
  }));
  if (JSON.stringify(actualFolders) !== JSON.stringify(expectedFolders)) throw invalid();

  // Verify lock settings
  const lockResults = await client.execute(
    `SELECT vault_id, ciphertext, nonce, updated_at FROM lock_settings WHERE vault_id = ?`,
    sharedEncryptedRows.parseLockSettingsRow,
    [dbParam(vaultId)]
  );
  const lock = lockResults[0];
  const expectedLock = payload.lockSettings == null ? undefined : JSON.parse(payload.lockSettings);
  if (Boolean(lock) !== (expectedLock !== undefined)) throw invalid();
  if (lock && expectedLock) {
    if (lock.ciphertext !== expectedLock.ciphertext || lock.nonce !== expectedLock.nonce)
      throw invalid();
  }

  await decryptLockSettings(key, payload.meta.id, payload.lockSettings ?? null);
}

async function stageVault(vaultId: string, key: CryptoKey, payload: BackupPayload): Promise<void> {
  const database = await openSharedDatabase();

  try {
    await database.withSchemaTransaction(VAULT_SCHEMA, async (transaction) => {
      const existing = await transaction.execute(
        `SELECT id FROM vaults WHERE id = ?`,
        (row) => parseText(row, "id"),
        [dbParam(vaultId)]
      );
      if (existing.length > 0) {
        throw new Error(
          "This vault ID already exists. Nothing was overwritten. Select the existing vault, or restore in a clean browser profile. Do not delete the source vault."
        );
      }

      await transaction.executeRaw(
        `INSERT INTO vaults (id, salt, iv, created_at, authentication, status) VALUES (?, ?, ?, ?, ?, 'ready')`,
        dbParams(
          payload.meta.id,
          payload.meta.salt,
          payload.meta.iv,
          payload.meta.createdAt,
          payload.authentication
        )
      );

      for (const record of payload.secrets) {
        await transaction.executeRaw(
          `INSERT INTO secrets (id, vault_id, ciphertext, nonce, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?)`,
          dbParams(
            record.id,
            vaultId,
            record.ciphertext,
            record.nonce,
            record.createdAt,
            record.updatedAt
          )
        );
      }

      for (const record of payload.folders) {
        await transaction.executeRaw(
          `INSERT INTO folders (id, vault_id, ciphertext, nonce, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?)`,
          dbParams(
            record.id,
            vaultId,
            record.ciphertext,
            record.nonce,
            record.createdAt,
            record.updatedAt
          )
        );
      }

      if (payload.lockSettings) {
        const lock = JSON.parse(payload.lockSettings);
        await transaction.executeRaw(
          `INSERT INTO lock_settings (vault_id, ciphertext, nonce, updated_at) VALUES (?, ?, ?, ?)`,
          dbParams(vaultId, lock.ciphertext, lock.nonce, new Date().toISOString())
        );
      }

      await verifySharedDb(vaultId, key, payload, transaction);
    });
  } finally {
    database.close();
  }
}
