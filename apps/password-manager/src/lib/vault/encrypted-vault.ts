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
  createAuthentication,
  decrypt,
  deriveKey,
  encrypt,
  fromBase64,
  generateAccountAsymmetricKeyPair,
  generateAccountKeyEnvelope,
  normalizeVaultName,
  parseAccountKeyEnvelope,
  toBase64,
  unwrapAccountKey,
  unwrapAccountPrivateKey,
  type VaultMeta,
  validateAccountKeyEnvelope,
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

export class VaultHandle implements VaultHandleLike {
  private readonly database: VaultDatabase;
  private unlockedKey: CryptoKey | undefined;
  private unlockedAccountKey: CryptoKey | undefined;
  private unlockedPrivateKey: CryptoKey | undefined;
  private readonly meta: VaultMeta;
  readonly name: string;
  readonly publicKey: string | undefined;
  private snapshotRevision = 0;
  private snapshotCache: { revision: number; promise: Promise<ItemSnapshot> } | undefined;
  private stopCommitListener: (() => void) | undefined;

  constructor(
    database: VaultDatabase,
    key: CryptoKey,
    meta: VaultMeta,
    name: string,
    accountKey?: CryptoKey,
    privateKey?: CryptoKey,
    publicKey?: string
  ) {
    this.database = database;
    this.unlockedKey = key;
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
    this.name = name;
    this.stopCommitListener = database.onCommit?.(() => this.invalidateSnapshot());
  }

  get id(): string {
    return this.meta.id;
  }

  private get key(): CryptoKey {
    if (!this.unlockedKey) throw new Error("Vault is locked.");
    return this.unlockedKey;
  }

  private get privateKey(): CryptoKey {
    if (!this.unlockedKey) throw new Error("Vault is locked");
    if (!this.unlockedPrivateKey) throw new Error("Vault has no account private key.");
    return this.unlockedPrivateKey;
  }

  async decryptWithPrivateKey(ciphertext: ArrayBuffer): Promise<ArrayBuffer> {
    return crypto.subtle.decrypt({ name: "RSA-OAEP" }, this.privateKey, ciphertext);
  }

  private async readSecrets(): Promise<Secret[]> {
    await this.database.verifyExists?.(this.id);
    const rows = await this.database.read(
      `SELECT id, vault_id, ciphertext, nonce, created_at, updated_at FROM secrets WHERE vault_id = ?`,
      this.database.encryptedRows.parseItemRow,
      [this.id]
    );
    return Promise.all(
      rows.map(async (secret) => {
        const plaintext = await decrypt(this.key, secret.ciphertext, secret.nonce);
        const parsed = v.parse(SecretSchema, JSON.parse(plaintext));
        if (parsed.id !== secret.id) {
          throw new Error(
            "Malformed vault snapshot. No partial records or folders were loaded. Check the complete backup; do not clear browser data."
          );
        }
        return parsed;
      })
    );
  }

  async loadSecrets(): Promise<Secret[]> {
    return this.readSecrets();
  }

  private async readFolders(): Promise<Folder[]> {
    await this.database.verifyExists?.(this.id);
    const rows = await this.database.read(
      `SELECT id, vault_id, ciphertext, nonce, created_at, updated_at FROM folders WHERE vault_id = ?`,
      this.database.encryptedRows.parseItemRow,
      [this.id]
    );
    return Promise.all(
      rows.map(async (folderRow) => {
        const plaintext = await decrypt(this.key, folderRow.ciphertext, folderRow.nonce);
        const folder = v.parse(FolderSchema, JSON.parse(plaintext));
        if (folder.id !== folderRow.id) {
          throw new Error(
            "Malformed vault snapshot. No partial records or folders were loaded. Check the complete backup; do not clear browser data."
          );
        }
        return folder;
      })
    );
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
    this.key;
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
      this.key;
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
    const current = await this.itemSnapshot();
    validateItemSnapshot(current);

    const statements: VaultWrite[] = [];
    for (const folder of mutation.folders ?? []) {
      const now = new Date().toISOString();
      statements.push(
        await this.encryptedWrite("folders", folder.id, JSON.stringify(folder), now, now)
      );
    }
    for (const item of mutation.upsert ?? []) {
      const now = new Date().toISOString();
      statements.push(
        await this.encryptedWrite("secrets", item.id, JSON.stringify(item), now, now)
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
    await this.database.writeBatch(statements);
    this.invalidateSnapshot();
  }

  private async encryptedWrite(
    table: "secrets" | "folders",
    id: string,
    plaintext: string,
    createdAt: string,
    updatedAt: string
  ): Promise<VaultWrite> {
    const { ciphertext, nonce } = await encrypt(this.key, plaintext);
    return {
      sql: `INSERT INTO ${table} (id, vault_id, ciphertext, nonce, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?)
            ON CONFLICT(id) DO UPDATE SET ciphertext = excluded.ciphertext, nonce = excluded.nonce, updated_at = excluded.updated_at`,
      params: [id, this.id, ciphertext, nonce, createdAt, updatedAt],
    };
  }

  async createFolder(name: string): Promise<Folder> {
    const folder: Folder = { id: crypto.randomUUID(), name };
    await this.mutateItems({ folders: [folder] });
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
    const rows = await this.database.read(
      `SELECT ciphertext, nonce FROM secrets WHERE id = ? AND vault_id = ?`,
      (row) => ({
        ciphertext: parseText(row, "ciphertext"),
        nonce: parseText(row, "nonce"),
      }),
      [secret.id, this.id]
    );
    if (!rows[0]) throw new Error("Secret not found");
    return decrypt(this.key, rows[0].ciphertext, rows[0].nonce);
  }

  async encryptAndStore(plaintext: string): Promise<Secret> {
    const item = v.parse(SecretSchema, JSON.parse(plaintext));
    const { sql, params } = await this.encryptedWrite(
      "secrets",
      item.id,
      plaintext,
      item.createdAt,
      item.updatedAt
    );
    await this.database.write(sql, params);
    this.invalidateSnapshot();
    return item;
  }

  async deleteSecret(id: string): Promise<void> {
    await this.mutateItems({ deleteIds: [id] });
  }

  async exportBackup(): Promise<string> {
    await this.database.verifyExists?.(this.id);
    const [{ items, folders }, lockSettings, metaResult] = await Promise.all([
      this.itemSnapshot(),
      this.loadLockSettings(),
      this.database.read(
        `SELECT authentication FROM vaults WHERE id = ?`,
        (row) => parseOptionalText(row, "authentication"),
        [this.id]
      ),
    ]);

    const authentication = metaResult[0];
    if (!authentication) throw new Error("Missing vault authentication.");
    const { encodeBackup } = await import("./backup");
    const secretsPayload = await Promise.all(
      items.map(async (item) => {
        const encrypted = await encrypt(this.key, JSON.stringify(item));
        return {
          id: item.id,
          ...encrypted,
          createdAt: new Date().toISOString(),
          updatedAt: new Date().toISOString(),
        };
      })
    );
    const foldersPayload = await Promise.all(
      folders.map(async (folder) => {
        const encrypted = await encrypt(this.key, JSON.stringify(folder));
        return {
          id: folder.id,
          ...encrypted,
          createdAt: new Date().toISOString(),
          updatedAt: new Date().toISOString(),
        };
      })
    );

    return encodeBackup(this.key, {
      meta: this.meta,
      authentication,
      name: this.name,
      secrets: secretsPayload,
      folders: foldersPayload,
      itemFormat: 3,
      lockSettings: await encryptLockSettings(this.key, this.id, lockSettings),
    });
  }

  async loadLockSettings(): Promise<LockSettings> {
    await this.database.verifyExists?.(this.id);
    const results = await this.database.read(
      `SELECT vault_id, ciphertext, nonce, updated_at FROM lock_settings WHERE vault_id = ?`,
      this.database.encryptedRows.parseLockSettingsRow,
      [this.id]
    );
    const saved = results[0];
    return decryptLockSettings(
      this.key,
      this.id,
      saved ? JSON.stringify({ ciphertext: saved.ciphertext, nonce: saved.nonce }) : null
    );
  }

  async saveLockSettings(settings: LockSettings): Promise<LockSettings> {
    await this.database.verifyExists?.(this.id);
    const encryptedJson = await encryptLockSettings(this.key, this.id, settings);
    const encrypted = JSON.parse(encryptedJson);
    await this.database.write(
      `INSERT INTO lock_settings (vault_id, ciphertext, nonce, updated_at) VALUES (?, ?, ?, ?)
         ON CONFLICT(vault_id) DO UPDATE SET ciphertext = excluded.ciphertext, nonce = excluded.nonce, updated_at = excluded.updated_at`,
      [this.id, encrypted.ciphertext, encrypted.nonce, new Date().toISOString()]
    );
    this.invalidateSnapshot();
    return settings;
  }

  close(): Promise<void> {
    this.stopCommitListener?.();
    this.stopCommitListener = undefined;
    this.invalidateSnapshot();
    this.unlockedKey = undefined;
    this.unlockedAccountKey = undefined;
    this.unlockedPrivateKey = undefined;
    return this.database.close();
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
  const { accountKey, envelope: wrappedAccountKey } = await generateAccountKeyEnvelope(
    key,
    meta.salt
  );
  const { envelope: asymmetricKeys, privateKey } =
    await generateAccountAsymmetricKeyPair(accountKey);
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
    key,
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
    salt
  );
  const key = await deriveKey(password, fromBase64(salt));
  const name = await verifyAuthentication(key, meta, authentication);
  let accountKey: CryptoKey | undefined;
  let privateKey: CryptoKey | undefined;
  let publicKey: string | undefined;
  let upgradedAuthentication: string | undefined;
  if (accountKeyEnvelope) {
    try {
      accountKey = await unwrapAccountKey(key, accountKeyEnvelope);
      if (accountKeyEnvelope.asymmetricKeys) {
        await validateAccountKeyEnvelope(accountKeyEnvelope);
        privateKey = await unwrapAccountPrivateKey(accountKey, accountKeyEnvelope.asymmetricKeys);
        publicKey = accountKeyEnvelope.asymmetricKeys.publicKey;
      } else {
        const generated = await generateAccountAsymmetricKeyPair(accountKey);
        const upgradedEnvelope = { ...accountKeyEnvelope, asymmetricKeys: generated.envelope };
        upgradedAuthentication = await createAuthentication(key, meta, name, upgradedEnvelope);
        privateKey = generated.privateKey;
        publicKey = generated.envelope.publicKey;
      }
    } catch {
      throw new Error("Wrong password or damaged vault account key envelope.");
    }
  }
  if (upgradedAuthentication) {
    await database.write("UPDATE vaults SET authentication = ? WHERE id = ?", [
      upgradedAuthentication,
      vaultId,
    ]);
  }
  return new VaultHandle(database, key, meta, name, accountKey, privateKey, publicKey);
}
