import type { RowParser } from "@ofsdk/sql";
import * as v from "valibot";
import {
  type Folder,
  FolderSchema,
  type ItemMutation,
  type ItemSnapshot,
  validateItemSnapshot,
} from "./folder";
import { decryptLockSettings, encryptLockSettings, type LockSettings } from "./lock";
import { type Secret, SecretSchema } from "./secrets/secret";
import {
  type AsymmetricKeyEnvelope,
  createAuthentication,
  decrypt,
  deriveKey,
  encrypt,
  fromBase64,
  generateAccountAsymmetricKeyPair,
  generateAccountKeyEnvelope,
  normalizeVaultName,
  parseAccountKeyEnvelope,
  rewrapAccountKeyEnvelope,
  toBase64,
  unwrapAccountKey,
  type VaultMeta,
  validateAccountKeyPair,
  verifyAuthentication,
} from "./storage/crypto";
import {
  type EncryptedRowParsers,
  parseOptionalText,
  parseText,
  type VaultRow,
} from "./storage/vault-format";
import type { VaultHandleLike } from "./types";

interface VaultWrite {
  sql: string;
  params: string[];
}

export interface VaultDatabase {
  read<T>(sql: string, parse: RowParser<T>, params: string[]): Promise<T[]>;
  write(sql: string, params: string[]): Promise<void>;
  writeBatch(statements: VaultWrite[]): Promise<void>;
  parseMeta: RowParser<VaultRow>;
  encryptedRows: EncryptedRowParsers;
  verifyExists?(id: string): Promise<void>;
  onCommit?(listener: () => void): () => void;
  close(): Promise<void>;
}

type EncryptedItemRow = ReturnType<EncryptedRowParsers["parseItemRow"]>;
type EncryptedLockSettingsRow = ReturnType<EncryptedRowParsers["parseLockSettingsRow"]>;

interface PersistedVaultRecords {
  secretRows: EncryptedItemRow[];
  folderRows: EncryptedItemRow[];
  lockSettingsRow?: EncryptedLockSettingsRow;
  secrets: Secret[];
  folders: Folder[];
  lockSettings: LockSettings;
}

async function readVaultRecords(
  database: VaultDatabase,
  id: string,
  key: CryptoKey
): Promise<PersistedVaultRecords> {
  const secretRows = await database.read(
    "SELECT id, vault_id, ciphertext, nonce, created_at, updated_at FROM secrets WHERE vault_id = ?",
    database.encryptedRows.parseItemRow,
    [id]
  );
  const folderRows = await database.read(
    "SELECT id, vault_id, ciphertext, nonce, created_at, updated_at FROM folders WHERE vault_id = ?",
    database.encryptedRows.parseItemRow,
    [id]
  );
  const [lockSettingsRow] = await database.read(
    "SELECT vault_id, ciphertext, nonce, updated_at FROM lock_settings WHERE vault_id = ?",
    database.encryptedRows.parseLockSettingsRow,
    [id]
  );
  const secrets = await Promise.all(
    secretRows.map(async (row) => {
      const secret = v.parse(
        SecretSchema,
        JSON.parse(await decrypt(key, row.ciphertext, row.nonce))
      );
      if (secret.id !== row.id) throw new Error("Malformed vault snapshot.");
      return secret;
    })
  );
  const folders = await Promise.all(
    folderRows.map(async (row) => {
      const folder = v.parse(
        FolderSchema,
        JSON.parse(await decrypt(key, row.ciphertext, row.nonce))
      );
      if (folder.id !== row.id) throw new Error("Malformed vault snapshot.");
      return folder;
    })
  );
  const lockSettings = await decryptLockSettings(
    key,
    id,
    lockSettingsRow
      ? JSON.stringify({ ciphertext: lockSettingsRow.ciphertext, nonce: lockSettingsRow.nonce })
      : null
  );
  return { secretRows, folderRows, lockSettingsRow, secrets, folders, lockSettings };
}

async function migrateVaultRecords(
  database: VaultDatabase,
  id: string,
  accountKey: CryptoKey,
  records: PersistedVaultRecords,
  authentication?: string
): Promise<void> {
  const statements = await Promise.all([
    ...records.secretRows.map(async (row, index): Promise<VaultWrite> => {
      const secret = records.secrets[index];
      if (!secret) throw new Error("Missing decrypted secret during vault migration.");
      const encrypted = await encrypt(accountKey, JSON.stringify(secret));
      return {
        sql: "UPDATE secrets SET ciphertext = ?, nonce = ? WHERE id = ? AND vault_id = ?",
        params: [encrypted.ciphertext, encrypted.nonce, row.id, id],
      };
    }),
    ...records.folderRows.map(async (row, index): Promise<VaultWrite> => {
      const folder = records.folders[index];
      if (!folder) throw new Error("Missing decrypted folder during vault migration.");
      const encrypted = await encrypt(accountKey, JSON.stringify(folder));
      return {
        sql: "UPDATE folders SET ciphertext = ?, nonce = ? WHERE id = ? AND vault_id = ?",
        params: [encrypted.ciphertext, encrypted.nonce, row.id, id],
      };
    }),
    ...(records.lockSettingsRow
      ? [
          (async (): Promise<VaultWrite> => {
            const encrypted = JSON.parse(
              await encryptLockSettings(accountKey, id, records.lockSettings)
            );
            return {
              sql: "UPDATE lock_settings SET ciphertext = ?, nonce = ? WHERE vault_id = ?",
              params: [encrypted.ciphertext, encrypted.nonce, id],
            };
          })(),
        ]
      : []),
  ]);
  if (authentication) {
    statements.push({
      sql: "UPDATE vaults SET authentication = ? WHERE id = ?",
      params: [authentication, id],
    });
  }
  await database.writeBatch(statements);
}

export class VaultHandle implements VaultHandleLike {
  private readonly database: VaultDatabase;
  private unlockedAccountKey: CryptoKey | undefined;
  private unlockedPrivateKey: CryptoKey | undefined;
  private readonly meta: VaultMeta;
  private unlockedName: string | undefined;
  readonly publicKey: string | undefined;
  private snapshotRevision = 0;
  private snapshotCache: { revision: number; promise: Promise<ItemSnapshot> } | undefined;
  private stopCommitListener: (() => void) | undefined;
  private lockGeneration = 0;
  private closePromise: Promise<void> | undefined;
  private readonly pendingWrites = new Set<Promise<void>>();

  constructor(
    database: VaultDatabase,
    meta: VaultMeta,
    name: string,
    accountKey: CryptoKey,
    privateKey?: CryptoKey,
    publicKey?: string
  ) {
    this.database = database;
    this.unlockedAccountKey = accountKey;
    this.unlockedPrivateKey = privateKey;
    this.publicKey = publicKey;
    if (this.unlockedAccountKey?.extractable) {
      throw new Error("Account Encryption Key must not be extractable.");
    }
    if (this.unlockedPrivateKey?.extractable) {
      throw new Error("Account private key must not be extractable.");
    }
    this.meta = meta;
    this.unlockedName = name;
    this.stopCommitListener = database.onCommit?.(() => this.invalidateSnapshot());
  }

  get name(): string {
    this.assertUnlocked();
    const name = this.unlockedName;
    if (!name) throw new Error("Vault is locked.");
    return name;
  }

  get id(): string {
    return this.meta.id;
  }

  private assertUnlocked(generation?: number): void {
    if (
      this.unlockedAccountKey === undefined ||
      (generation !== undefined && generation !== this.lockGeneration)
    ) {
      throw new Error("Vault is locked.");
    }
  }

  private currentGeneration(): number {
    this.assertUnlocked();
    return this.lockGeneration;
  }

  private get key(): CryptoKey {
    this.assertUnlocked();
    const key = this.unlockedAccountKey;
    if (!key) throw new Error("Vault is locked.");
    return key;
  }

  private get privateKey(): CryptoKey {
    this.assertUnlocked();
    const key = this.unlockedPrivateKey;
    if (!key) throw new Error("Vault has no account private key.");
    return key;
  }

  private async write(generation: number, action: () => Promise<void>): Promise<void> {
    this.assertUnlocked(generation);
    const pending = Promise.resolve().then(() => {
      this.assertUnlocked(generation);
      return action();
    });
    this.pendingWrites.add(pending);
    try {
      await pending;
    } catch (cause) {
      this.assertUnlocked(generation);
      throw cause;
    } finally {
      this.pendingWrites.delete(pending);
    }
  }

  async decryptWithPrivateKey(ciphertext: ArrayBuffer): Promise<ArrayBuffer> {
    const generation = this.currentGeneration();
    const plaintext = await crypto.subtle.decrypt(
      { name: "RSA-OAEP" },
      this.privateKey,
      ciphertext
    );
    this.assertUnlocked(generation);
    return plaintext;
  }

  private async readSecrets(): Promise<Secret[]> {
    const generation = this.currentGeneration();
    await this.database.verifyExists?.(this.id);
    this.assertUnlocked(generation);
    const rows = await this.database.read(
      `SELECT id, vault_id, ciphertext, nonce, created_at, updated_at FROM secrets WHERE vault_id = ?`,
      this.database.encryptedRows.parseItemRow,
      [this.id]
    );
    this.assertUnlocked(generation);
    const secrets = await Promise.all(
      rows.map(async (secret) => {
        const plaintext = await decrypt(this.key, secret.ciphertext, secret.nonce);
        this.assertUnlocked(generation);
        const parsed = v.parse(SecretSchema, JSON.parse(plaintext));
        if (parsed.id !== secret.id) {
          throw new Error(
            "Malformed vault snapshot. No partial records or folders were loaded. Check the complete backup; do not clear browser data."
          );
        }
        return parsed;
      })
    );
    this.assertUnlocked(generation);
    return secrets;
  }

  async loadSecrets(): Promise<Secret[]> {
    return this.readSecrets();
  }

  private async readFolders(): Promise<Folder[]> {
    const generation = this.currentGeneration();
    await this.database.verifyExists?.(this.id);
    this.assertUnlocked(generation);
    const rows = await this.database.read(
      `SELECT id, vault_id, ciphertext, nonce, created_at, updated_at FROM folders WHERE vault_id = ?`,
      this.database.encryptedRows.parseItemRow,
      [this.id]
    );
    this.assertUnlocked(generation);
    const folders = await Promise.all(
      rows.map(async (folderRow) => {
        const plaintext = await decrypt(this.key, folderRow.ciphertext, folderRow.nonce);
        this.assertUnlocked(generation);
        const folder = v.parse(FolderSchema, JSON.parse(plaintext));
        if (folder.id !== folderRow.id) {
          throw new Error(
            "Malformed vault snapshot. No partial records or folders were loaded. Check the complete backup; do not clear browser data."
          );
        }
        return folder;
      })
    );
    this.assertUnlocked(generation);
    return folders;
  }

  async loadFolders(): Promise<Folder[]> {
    return this.readFolders();
  }

  private invalidateSnapshot(): void {
    this.snapshotRevision++;
    this.snapshotCache = undefined;
  }

  invalidateItemsCache(): void {
    this.invalidateSnapshot();
  }

  private async itemSnapshot(): Promise<ItemSnapshot> {
    const generation = this.currentGeneration();
    let cache = this.snapshotCache;
    if (!cache || cache.revision !== this.snapshotRevision) {
      const revision = this.snapshotRevision;
      const promise = (async () => {
        const [items, folders] = await Promise.all([this.readSecrets(), this.readFolders()]);
        const folderIds = new Set(folders.map(({ id }) => id));
        // Folder deletion wins over encrypted references, without rewriting their history.
        return {
          items: items.map((item) =>
            item.folderId != null && !folderIds.has(item.folderId)
              ? { ...item, folderId: null }
              : item
          ),
          folders,
        };
      })();
      cache = { revision, promise };
      this.snapshotCache = cache;
    }

    try {
      const snapshot = await cache.promise;
      this.assertUnlocked(generation);
      if (cache.revision !== this.snapshotRevision) return this.itemSnapshot();
      return structuredClone(snapshot);
    } catch (cause) {
      if (this.snapshotCache === cache) this.snapshotCache = undefined;
      throw cause;
    }
  }

  async readItems(): Promise<ItemSnapshot> {
    return this.itemSnapshot();
  }

  async prepareItems(): Promise<ItemSnapshot> {
    return this.readItems();
  }

  async mutateItems(mutation: ItemMutation): Promise<void> {
    const generation = this.currentGeneration();
    const current = await this.itemSnapshot();
    this.assertUnlocked(generation);
    validateItemSnapshot(current);

    const statements: VaultWrite[] = [];
    for (const folder of mutation.folders ?? []) {
      const now = new Date().toISOString();
      statements.push(
        await this.encryptedWrite(
          generation,
          "folders",
          folder.id,
          JSON.stringify(folder),
          now,
          now
        )
      );
    }
    for (const item of mutation.upsert ?? []) {
      const now = new Date().toISOString();
      statements.push(
        await this.encryptedWrite(generation, "secrets", item.id, JSON.stringify(item), now, now)
      );
    }
    for (const id of mutation.deleteIds ?? []) {
      statements.push({
        sql: "DELETE FROM secrets WHERE id = ? AND vault_id = ?",
        params: [id, this.id],
      });
    }
    for (const id of mutation.deleteFolderIds ?? []) {
      statements.push({
        sql: "DELETE FROM folders WHERE id = ? AND vault_id = ?",
        params: [id, this.id],
      });
    }
    await this.write(generation, () => this.database.writeBatch(statements));
    this.assertUnlocked(generation);
    this.invalidateSnapshot();
  }

  private async encryptedWrite(
    generation: number,
    table: "secrets" | "folders",
    id: string,
    plaintext: string,
    createdAt: string,
    updatedAt: string
  ): Promise<VaultWrite> {
    this.assertUnlocked(generation);
    const { ciphertext, nonce } = await encrypt(this.key, plaintext);
    this.assertUnlocked(generation);
    return {
      sql: `INSERT INTO ${table} (id, vault_id, ciphertext, nonce, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?)
            ON CONFLICT(id) DO UPDATE SET ciphertext = excluded.ciphertext, nonce = excluded.nonce, updated_at = excluded.updated_at`,
      params: [id, this.id, ciphertext, nonce, createdAt, updatedAt],
    };
  }

  async createFolder(name: string): Promise<Folder> {
    const generation = this.currentGeneration();
    const folder: Folder = { id: crypto.randomUUID(), name };
    await this.mutateItems({ folders: [folder] });
    this.assertUnlocked(generation);
    return folder;
  }

  async renameFolder(folderId: string, name: string): Promise<void> {
    const folders = (await this.itemSnapshot()).folders.map((f) =>
      f.id === folderId ? { ...f, name } : f
    );
    await this.mutateItems({ folders });
  }

  async moveItems(itemIds: string[], folderId: string | null): Promise<void> {
    const items = (await this.itemSnapshot()).items;
    const moving = items.filter((item) => itemIds.includes(item.id));
    if (moving.length !== itemIds.length) {
      throw new Error("Some items not found");
    }
    const updated = moving.map((item) => ({ ...item, folderId }));
    await this.mutateItems({ upsert: updated });
  }

  async deleteFolder(folderId: string): Promise<void> {
    await this.mutateItems({ deleteFolderIds: [folderId] });
  }

  async decryptSecret(secret: Secret): Promise<string> {
    const generation = this.currentGeneration();
    const rows = await this.database.read(
      `SELECT ciphertext, nonce FROM secrets WHERE id = ? AND vault_id = ?`,
      (row) => ({
        ciphertext: parseText(row, "ciphertext"),
        nonce: parseText(row, "nonce"),
      }),
      [secret.id, this.id]
    );
    this.assertUnlocked(generation);
    if (!rows[0]) throw new Error("Secret not found");
    const plaintext = await decrypt(this.key, rows[0].ciphertext, rows[0].nonce);
    this.assertUnlocked(generation);
    return plaintext;
  }

  async encryptAndStore(plaintext: string): Promise<Secret> {
    const generation = this.currentGeneration();
    const item = v.parse(SecretSchema, JSON.parse(plaintext));
    const { sql, params } = await this.encryptedWrite(
      generation,
      "secrets",
      item.id,
      plaintext,
      item.createdAt,
      item.updatedAt
    );
    this.assertUnlocked(generation);
    await this.write(generation, () => this.database.write(sql, params));
    this.assertUnlocked(generation);
    this.invalidateSnapshot();
    return item;
  }

  async deleteSecret(id: string): Promise<void> {
    await this.mutateItems({ deleteIds: [id] });
  }

  async exportBackup(): Promise<string> {
    const generation = this.currentGeneration();
    await this.database.verifyExists?.(this.id);
    this.assertUnlocked(generation);
    const [secretRows, folderRows, lockSettingsRows, metaResult] = await Promise.all([
      this.database.read(
        "SELECT id, vault_id, ciphertext, nonce, created_at, updated_at FROM secrets WHERE vault_id = ?",
        this.database.encryptedRows.parseItemRow,
        [this.id]
      ),
      this.database.read(
        "SELECT id, vault_id, ciphertext, nonce, created_at, updated_at FROM folders WHERE vault_id = ?",
        this.database.encryptedRows.parseItemRow,
        [this.id]
      ),
      this.database.read(
        "SELECT vault_id, ciphertext, nonce, updated_at FROM lock_settings WHERE vault_id = ?",
        this.database.encryptedRows.parseLockSettingsRow,
        [this.id]
      ),
      this.database.read(
        `SELECT authentication FROM vaults WHERE id = ?`,
        (row) => parseOptionalText(row, "authentication"),
        [this.id]
      ),
    ]);
    this.assertUnlocked(generation);

    const authentication = metaResult[0];
    if (!authentication) throw new Error("Missing vault authentication.");
    const { encodeBackup } = await import("./backup");
    this.assertUnlocked(generation);
    const secretsPayload = secretRows.map(({ id, ciphertext, nonce, createdAt, updatedAt }) => ({
      id,
      ciphertext,
      nonce,
      createdAt,
      updatedAt,
    }));
    const foldersPayload = folderRows.map(({ id, ciphertext, nonce, createdAt, updatedAt }) => ({
      id,
      ciphertext,
      nonce,
      createdAt,
      updatedAt,
    }));
    const lockSettings = lockSettingsRows[0];
    const encryptedSettings = lockSettings
      ? JSON.stringify({ ciphertext: lockSettings.ciphertext, nonce: lockSettings.nonce })
      : null;
    const backup = await encodeBackup(this.key, {
      meta: this.meta,
      authentication,
      name: this.name,
      secrets: secretsPayload,
      folders: foldersPayload,
      itemFormat: 3,
      lockSettings: encryptedSettings,
    });
    this.assertUnlocked(generation);
    return backup;
  }

  async loadLockSettings(): Promise<LockSettings> {
    const generation = this.currentGeneration();
    await this.database.verifyExists?.(this.id);
    this.assertUnlocked(generation);
    const results = await this.database.read(
      `SELECT vault_id, ciphertext, nonce, updated_at FROM lock_settings WHERE vault_id = ?`,
      this.database.encryptedRows.parseLockSettingsRow,
      [this.id]
    );
    this.assertUnlocked(generation);
    const saved = results[0];
    const settings = await decryptLockSettings(
      this.key,
      this.id,
      saved ? JSON.stringify({ ciphertext: saved.ciphertext, nonce: saved.nonce }) : null
    );
    this.assertUnlocked(generation);
    return settings;
  }

  async saveLockSettings(settings: LockSettings): Promise<LockSettings> {
    const generation = this.currentGeneration();
    await this.database.verifyExists?.(this.id);
    this.assertUnlocked(generation);
    const encryptedJson = await encryptLockSettings(this.key, this.id, settings);
    this.assertUnlocked(generation);
    const encrypted = JSON.parse(encryptedJson);
    await this.write(generation, () =>
      this.database.write(
        `INSERT INTO lock_settings (vault_id, ciphertext, nonce, updated_at) VALUES (?, ?, ?, ?)
         ON CONFLICT(vault_id) DO UPDATE SET ciphertext = excluded.ciphertext, nonce = excluded.nonce, updated_at = excluded.updated_at`,
        [this.id, encrypted.ciphertext, encrypted.nonce, new Date().toISOString()]
      )
    );
    this.assertUnlocked(generation);
    this.invalidateSnapshot();
    return settings;
  }

  async rewrapMasterPassword(currentPassword: string, newPassword: string): Promise<void> {
    const generation = this.currentGeneration();
    if (!newPassword) throw new Error("Master password is required.");
    await this.database.verifyExists?.(this.id);
    this.assertUnlocked(generation);
    const [storedAuthentication] = await this.database.read(
      "SELECT authentication FROM vaults WHERE id = ?",
      (row) => parseOptionalText(row, "authentication"),
      [this.id]
    );
    if (!storedAuthentication) throw new Error("Missing vault authentication.");
    const proof = JSON.parse(storedAuthentication);
    const envelope = parseAccountKeyEnvelope(proof?.accountKeyEnvelope, this.meta.salt, this.meta);
    if (!envelope) throw new Error("Missing Password Manager account key envelope.");

    const oldWrappingKey = await deriveKey(currentPassword, fromBase64(this.meta.salt));
    const name = await verifyAuthentication(oldWrappingKey, this.meta, storedAuthentication);
    const persistedAccountKey = await unwrapAccountKey(oldWrappingKey, envelope, this.meta);
    const challenge = crypto.getRandomValues(new Uint8Array(32));
    const nonce = crypto.getRandomValues(new Uint8Array(12));
    const ciphertext = await crypto.subtle.encrypt(
      { name: "AES-GCM", iv: nonce },
      this.key,
      challenge
    );
    const decrypted = new Uint8Array(
      await crypto.subtle.decrypt({ name: "AES-GCM", iv: nonce }, persistedAccountKey, ciphertext)
    );
    if (
      decrypted.length !== challenge.length ||
      !decrypted.every((byte, i) => byte === challenge[i])
    ) {
      throw new Error("The stored Account Encryption Key does not match this unlocked vault.");
    }
    await validateAccountKeyPair(persistedAccountKey, envelope, this.meta);
    if (envelope.asymmetricKeys?.publicKey !== this.publicKey) {
      throw new Error("The stored account key pair does not match this unlocked vault.");
    }

    const newWrappingKey = await deriveKey(newPassword, fromBase64(this.meta.salt));
    const updatedEnvelope = await rewrapAccountKeyEnvelope(
      oldWrappingKey,
      newWrappingKey,
      persistedAccountKey,
      envelope,
      this.meta
    );
    const updatedAuthentication = await createAuthentication(
      newWrappingKey,
      this.meta,
      name,
      updatedEnvelope
    );
    this.assertUnlocked(generation);
    await this.write(generation, () =>
      this.database.write("UPDATE vaults SET authentication = ? WHERE id = ?", [
        updatedAuthentication,
        this.id,
      ])
    );
    this.assertUnlocked(generation);
  }

  close(): Promise<void> {
    if (this.unlockedAccountKey === undefined) return this.closePromise ?? Promise.resolve();
    this.lockGeneration++;
    this.stopCommitListener?.();
    this.stopCommitListener = undefined;
    this.invalidateSnapshot();
    this.unlockedAccountKey = undefined;
    this.unlockedPrivateKey = undefined;
    this.unlockedName = undefined;
    const databaseClose = Promise.resolve().then(() => this.database.close());
    this.closePromise = (async () => {
      await Promise.allSettled([...this.pendingWrites]);
      await databaseClose;
    })();
    return this.closePromise;
  }
}

export async function createEncryptedVault(
  database: VaultDatabase,
  password: string,
  name: string
): Promise<VaultHandle> {
  const salt = crypto.getRandomValues(new Uint8Array(16));
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const key = await deriveKey(password, salt.buffer);
  const meta: VaultMeta = {
    id: crypto.randomUUID(),
    salt: toBase64(salt),
    iv: toBase64(iv),
    createdAt: new Date().toISOString(),
  };
  const vaultName = normalizeVaultName(name);
  const { accountKey, envelope: wrappedAccountKey } = await generateAccountKeyEnvelope(key, meta);
  const { envelope: asymmetricKeys, privateKey } = await generateAccountAsymmetricKeyPair(
    accountKey,
    meta
  );
  const envelope = { ...wrappedAccountKey, asymmetricKeys };
  const authentication = await createAuthentication(key, meta, vaultName, envelope);
  await database.writeBatch([
    {
      sql: `INSERT INTO vaults (id, salt, iv, created_at, authentication, status) VALUES (?, ?, ?, ?, ?, 'ready')`,
      params: [meta.id, meta.salt, meta.iv, meta.createdAt, authentication],
    },
  ]);
  return new VaultHandle(
    database,
    meta,
    vaultName,
    accountKey,
    privateKey,
    asymmetricKeys.publicKey
  );
}

export async function unlockEncryptedVault(
  database: VaultDatabase,
  password: string,
  id: string
): Promise<VaultHandle | null> {
  const [row] = await database.read(
    `SELECT id, salt, iv, created_at, authentication, status FROM vaults WHERE id = ?`,
    database.parseMeta,
    [id]
  );
  if (!row) return null;

  const { id: vaultId, salt, iv, createdAt, authentication } = row;
  const meta = { id: vaultId, salt, iv, createdAt };
  if (!authentication) throw new Error("Unsupported vault: missing vault authentication.");
  let proof: unknown;
  try {
    proof = JSON.parse(authentication);
  } catch {
    proof = undefined;
  }
  const accountKeyEnvelope = parseAccountKeyEnvelope(
    proof && typeof proof === "object"
      ? (proof as { accountKeyEnvelope?: unknown }).accountKeyEnvelope
      : undefined,
    salt,
    meta
  );
  const wrappingKey = await deriveKey(password, fromBase64(salt));
  const name = await verifyAuthentication(wrappingKey, meta, authentication);
  let accountKey: CryptoKey;
  let privateKey: CryptoKey;
  let publicKey: string;
  let upgradedAuthentication: string | undefined;
  if (accountKeyEnvelope) {
    try {
      accountKey = await unwrapAccountKey(wrappingKey, accountKeyEnvelope, meta);
      let replacementAsymmetricKeys: AsymmetricKeyEnvelope | undefined;
      if (accountKeyEnvelope.asymmetricKeys) {
        privateKey = await validateAccountKeyPair(accountKey, accountKeyEnvelope, meta);
        publicKey = accountKeyEnvelope.asymmetricKeys.publicKey;
      } else {
        const generated = await generateAccountAsymmetricKeyPair(accountKey, meta);
        replacementAsymmetricKeys = generated.envelope;
        privateKey = generated.privateKey;
        publicKey = generated.envelope.publicKey;
      }
      if (accountKeyEnvelope.version !== 2 || accountKeyEnvelope.asymmetricKeys === undefined) {
        const upgradedEnvelope = await rewrapAccountKeyEnvelope(
          wrappingKey,
          wrappingKey,
          accountKey,
          accountKeyEnvelope,
          meta,
          replacementAsymmetricKeys
        );
        upgradedAuthentication = await createAuthentication(
          wrappingKey,
          meta,
          name,
          upgradedEnvelope
        );
      }
    } catch {
      throw new Error("Wrong password or damaged vault account key envelope.");
    }

    try {
      await readVaultRecords(database, vaultId, accountKey);
    } catch (accountKeyError) {
      let legacyRecords: PersistedVaultRecords;
      try {
        legacyRecords = await readVaultRecords(database, vaultId, wrappingKey);
      } catch {
        throw accountKeyError;
      }
      await migrateVaultRecords(
        database,
        vaultId,
        accountKey,
        legacyRecords,
        upgradedAuthentication
      );
      upgradedAuthentication = undefined;
    }
  } else {
    const generated = await generateAccountKeyEnvelope(wrappingKey, meta);
    accountKey = generated.accountKey;
    const asymmetric = await generateAccountAsymmetricKeyPair(accountKey, meta);
    const envelope = { ...generated.envelope, asymmetricKeys: asymmetric.envelope };
    privateKey = asymmetric.privateKey;
    publicKey = asymmetric.envelope.publicKey;
    const legacyRecords = await readVaultRecords(database, vaultId, wrappingKey);
    const updatedAuthentication = await createAuthentication(wrappingKey, meta, name, envelope);
    await migrateVaultRecords(database, vaultId, accountKey, legacyRecords, updatedAuthentication);
  }

  if (upgradedAuthentication) {
    await database.write("UPDATE vaults SET authentication = ? WHERE id = ?", [
      upgradedAuthentication,
      vaultId,
    ]);
  }
  return new VaultHandle(database, meta, name, accountKey, privateKey, publicKey);
}
