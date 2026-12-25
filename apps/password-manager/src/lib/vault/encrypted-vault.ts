import type { RowParser } from "@ofsdk/sql";
import * as v from "valibot";
import { changeUserIdentityPassword, openUserIdentity, type UserIdentity } from "../user-identity";
import {
  type Folder,
  FolderSchema,
  type ItemMutation,
  type ItemSnapshot,
  validateItemSnapshot,
} from "./folder";
import { decryptLockSettings, encryptLockSettings, type LockSettings } from "./lock";
import { type Secret, SecretSchema } from "./secrets/secret";
import { decrypt, encrypt, normalizeVaultName, toBase64 } from "./storage/crypto";
import { LOCAL_IDENTITY_SUBJECT } from "./storage/local-shared-vaults";
import {
  createVaultKey,
  openVaultKey,
  protectVaultKey,
  readProtectedVaultKey,
  wrapVaultKeyToMember,
} from "./storage/protected-vault-key";
import {
  type EncryptedRowParsers,
  PRIMARY_VAULT_DATABASE_NAME,
  parseProtectedVaultKey,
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
  write(sql: string, params: string[], guard?: () => void): Promise<void>;
  writeBatch(statements: VaultWrite[], guard?: () => void): Promise<void>;
  parseMeta: RowParser<VaultRow>;
  encryptedRows: EncryptedRowParsers;
  verifyExists?(id: string): Promise<void>;
  onCommit?(listener: () => void): () => void;
  close(): Promise<void>;
}

function readVaultProtectedKeys(database: VaultDatabase, id: string) {
  return database.read(
    "SELECT id, vault_id, ciphertext FROM protected_vault_keys WHERE vault_id = ? ORDER BY id",
    parseProtectedVaultKey,
    [id]
  );
}

async function readVaultRecords(
  database: VaultDatabase,
  id: string,
  key: CryptoKey
): Promise<void> {
  const secretRows = await database.read(
    "SELECT id, vault_id, ciphertext, nonce, created_at, updated_at FROM secrets WHERE vault_id = ? ORDER BY id",
    database.encryptedRows.parseItemRow,
    [id]
  );
  const folderRows = await database.read(
    "SELECT id, vault_id, ciphertext, nonce, created_at, updated_at FROM folders WHERE vault_id = ? ORDER BY id",
    database.encryptedRows.parseItemRow,
    [id]
  );
  const [lockSettingsRow] = await database.read(
    "SELECT vault_id, ciphertext, nonce, updated_at FROM lock_settings WHERE vault_id = ?",
    database.encryptedRows.parseLockSettingsRow,
    [id]
  );
  await Promise.all(
    secretRows.map(async (row) => {
      const secret = v.parse(
        SecretSchema,
        JSON.parse(await decrypt(key, row.ciphertext, row.nonce))
      );
      if (secret.id !== row.id) throw new Error("Malformed vault snapshot.");
      return secret;
    })
  );
  await Promise.all(
    folderRows.map(async (row) => {
      const folder = v.parse(
        FolderSchema,
        JSON.parse(await decrypt(key, row.ciphertext, row.nonce))
      );
      if (folder.id !== row.id) throw new Error("Malformed vault snapshot.");
      return folder;
    })
  );
  await decryptLockSettings(
    key,
    id,
    lockSettingsRow
      ? JSON.stringify({ ciphertext: lockSettingsRow.ciphertext, nonce: lockSettingsRow.nonce })
      : null
  );
}

export class VaultHandle implements VaultHandleLike {
  private readonly database: VaultDatabase;
  private unlockedVaultKey: CryptoKey | undefined;
  private readonly vaultId: string;
  private unlockedName: string | undefined;
  private snapshotRevision = 0;
  private snapshotCache: { revision: number; promise: Promise<ItemSnapshot> } | undefined;
  private stopCommitListener: (() => void) | undefined;
  private readonly invalidateAfterWrite: boolean;
  private lockGeneration = 0;
  private checkDeadline: (() => void) | undefined;
  private closePromise: Promise<void> | undefined;
  private readonly pendingWrites = new Set<Promise<void>>();
  /** The vault key bytes, kept only while the vault is unlocked, for wrapping to a member. */
  private unlockedVaultKeyBytes: Uint8Array | undefined;
  readonly subject: string;
  readonly databaseName: string;
  private readonly vaultCreatedAt: string;

  constructor(
    database: VaultDatabase,
    id: string,
    name: string,
    key: CryptoKey,
    vaultKey: Uint8Array,
    createdAt: string,
    subject = LOCAL_IDENTITY_SUBJECT,
    databaseName = PRIMARY_VAULT_DATABASE_NAME,
    watchCommits = true
  ) {
    this.database = database;
    this.subject = subject;
    this.databaseName = databaseName;
    if (key.extractable) throw new Error("Vault key must not be extractable.");
    this.unlockedVaultKey = key;
    this.unlockedVaultKeyBytes = vaultKey;
    this.vaultId = id;
    this.vaultCreatedAt = createdAt;
    this.unlockedName = name;
    this.invalidateAfterWrite = database.onCommit === undefined;
    if (watchCommits) this.stopCommitListener = database.onCommit?.(() => this.invalidateSnapshot());
  }

  get name(): string {
    this.assertUnlocked();
    const name = this.unlockedName;
    if (!name) throw new Error("Vault is locked.");
    return name;
  }

  get id(): string {
    return this.vaultId;
  }

  /** Report commits to this vault's local database, while unlocked. */
  onCommit(listener: () => void): () => void {
    return this.database.onCommit?.(listener) ?? (() => {});
  }

  /**
   * Wraps this vault's key for one member. The protected key carries the vault context, so a
   * member cannot use it in another vault. Only ciphertext leaves the device.
   */
  async wrapVaultKey(memberPublicKey: string): Promise<string> {
    this.assertUnlocked();
    const vaultKey = this.unlockedVaultKeyBytes;
    if (!vaultKey) throw new Error("Vault is locked.");
    const generation = this.lockGeneration;
    const wrapped = await wrapVaultKeyToMember(
      { id: this.vaultId, createdAt: this.vaultCreatedAt },
      memberPublicKey,
      vaultKey
    );
    this.assertUnlocked(generation);
    return wrapped;
  }

  /** Key material for trusted extension session storage only. */
  exportResumeKey(): string {
    this.assertUnlocked();
    if (!this.unlockedVaultKeyBytes) throw new Error("Vault is locked.");
    return toBase64(this.unlockedVaultKeyBytes);
  }

  async protectForAccount(publicKey: string, guard: () => void): Promise<void> {
    const generation = this.currentGeneration();
    const ciphertext = await this.wrapVaultKey(publicKey);
    await this.write(generation, () =>
      this.database.write(
        "INSERT INTO protected_vault_keys (id, vault_id, ciphertext) VALUES (?, ?, ?)",
        [crypto.randomUUID(), this.id, ciphertext],
        () => {
          this.assertUnlocked(generation);
          guard();
        }
      )
    );
  }

  setDeadlineCheck(check: () => void): void {
    this.checkDeadline = check;
  }

  private assertUnlocked(generation?: number): void {
    this.checkDeadline?.();
    if (
      this.unlockedVaultKey === undefined ||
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
    const key = this.unlockedVaultKey;
    if (!key) throw new Error("Vault is locked.");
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

  private async readSecrets(): Promise<Secret[]> {
    const generation = this.currentGeneration();
    await this.database.verifyExists?.(this.id);
    this.assertUnlocked(generation);
    const rows = await this.database.read(
      `SELECT id, vault_id, ciphertext, nonce, created_at, updated_at FROM secrets WHERE vault_id = ? ORDER BY id`,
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
            "Malformed vault snapshot. No partial records or folders were loaded. Do not clear browser data."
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
      `SELECT id, vault_id, ciphertext, nonce, created_at, updated_at FROM folders WHERE vault_id = ? ORDER BY id`,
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
            "Malformed vault snapshot. No partial records or folders were loaded. Do not clear browser data."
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
    await this.write(generation, () =>
      this.database.writeBatch(statements, () => this.assertUnlocked(generation))
    );
    this.assertUnlocked(generation);
    if (this.invalidateAfterWrite) this.invalidateSnapshot();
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
    await this.write(generation, () =>
      this.database.write(sql, params, () => this.assertUnlocked(generation))
    );
    this.assertUnlocked(generation);
    if (this.invalidateAfterWrite) this.invalidateSnapshot();
    return item;
  }

  async deleteSecret(id: string): Promise<void> {
    await this.mutateItems({ deleteIds: [id] });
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
        [this.id, encrypted.ciphertext, encrypted.nonce, new Date().toISOString()],
        () => this.assertUnlocked(generation)
      )
    );
    this.assertUnlocked(generation);
    if (this.invalidateAfterWrite) this.invalidateSnapshot();
    return settings;
  }

  async confirmMasterPassword(password: string): Promise<void> {
    const generation = this.currentGeneration();
    if (!password) throw new Error("Master password is required.");
    await this.database.verifyExists?.(this.id);
    this.assertUnlocked(generation);
    const protectedKeys = await readVaultProtectedKeys(this.database, this.id);
    this.assertUnlocked(generation);
    const { privateKey } = await openUserIdentity(this.subject, password, false);
    this.assertUnlocked(generation);
    const context = { id: this.id, createdAt: this.vaultCreatedAt };
    for (const { ciphertext } of protectedKeys) {
      const candidate = await readProtectedVaultKey(context, privateKey, ciphertext);
      try {
        this.assertUnlocked(generation);
        const current = this.unlockedVaultKeyBytes;
        if (
          candidate &&
          current?.length === candidate.length &&
          candidate.reduce((diff, byte, index) => diff | (byte ^ (current[index] ?? 0)), 0) === 0
        ) {
          return;
        }
      } finally {
        candidate?.fill(0);
      }
    }
    throw new Error("No matching protected key for this User and vault.");
  }

  async rewrapMasterPassword(currentPassword: string, newPassword: string): Promise<void> {
    const generation = this.currentGeneration();
    if (!newPassword) throw new Error("Master password is required.");
    await this.database.verifyExists?.(this.id);
    this.assertUnlocked(generation);
    await this.write(generation, () =>
      changeUserIdentityPassword(this.subject, currentPassword, newPassword, () =>
        this.assertUnlocked(generation)
      )
    );
    this.assertUnlocked(generation);
  }

  close(): Promise<void> {
    if (this.unlockedVaultKey === undefined) return this.closePromise ?? Promise.resolve();
    this.lockGeneration++;
    this.stopCommitListener?.();
    this.stopCommitListener = undefined;
    this.invalidateSnapshot();
    this.unlockedVaultKey = undefined;
    this.checkDeadline = undefined;
    this.unlockedVaultKeyBytes?.fill(0);
    this.unlockedVaultKeyBytes = undefined;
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
  name: string,
  id: string,
  publicKey: CryptoKey,
  databaseName: string,
  guard?: () => void,
  subject = LOCAL_IDENTITY_SUBJECT,
  watchCommits = true
): Promise<VaultHandle> {
  const vaultName = normalizeVaultName(name);
  const createdAt = new Date().toISOString();
  const vaultKey = createVaultKey();
  const ciphertext = await protectVaultKey({ id, createdAt }, publicKey, vaultKey);
  const key = await openVaultKey(vaultKey);
  try {
    guard?.();
    await database.writeBatch(
      [
        {
          sql: "INSERT INTO vaults (id, name, created_at, status) VALUES (?, ?, ?, 'ready')",
          params: [id, vaultName, createdAt],
        },
        {
          sql: "INSERT INTO protected_vault_keys (id, vault_id, ciphertext) VALUES (?, ?, ?)",
          params: [crypto.randomUUID(), id, ciphertext],
        },
      ],
      guard
    );
  } catch (error) {
    vaultKey.fill(0);
    throw error;
  }
  return new VaultHandle(
    database,
    id,
    vaultName,
    key,
    vaultKey,
    createdAt,
    subject,
    databaseName,
    watchCommits
  );
}

export async function unlockEncryptedVault(
  database: VaultDatabase,
  credential: string | UserIdentity,
  id: string,
  subject = LOCAL_IDENTITY_SUBJECT,
  databaseName = PRIMARY_VAULT_DATABASE_NAME,
  watchCommits = true
): Promise<VaultHandle | null> {
  const [row] = await database.read(
    "SELECT id, name, created_at, status FROM vaults WHERE id = ?",
    database.parseMeta,
    [id]
  );
  if (!row) return null;

  const identity =
    typeof credential === "string"
      ? await openUserIdentity(subject, credential, false)
      : credential;
  if (identity.record.subject !== subject) throw new Error("Vault identity does not match.");
  const { privateKey } = identity;
  const protectedKeys = await readVaultProtectedKeys(database, id);
  for (const { ciphertext } of protectedKeys) {
    const vaultKey = await readProtectedVaultKey(row, privateKey, ciphertext);
    if (!vaultKey) continue;
    return openWithVaultKey(database, row, vaultKey, subject, databaseName, watchCommits);
  }
  throw new Error("No protected key for this User and vault.");
}

export async function resumeEncryptedVault(
  database: VaultDatabase,
  id: string,
  subject: string,
  databaseName: string,
  vaultKey: Uint8Array<ArrayBuffer>,
  watchCommits = true
): Promise<VaultHandle> {
  const [row] = await database.read(
    "SELECT id, name, created_at, status FROM vaults WHERE id = ?",
    database.parseMeta,
    [id]
  );
  if (!row || vaultKey.length !== 32) throw new Error("Invalid vault resume capability.");
  return openWithVaultKey(database, row, vaultKey, subject, databaseName, watchCommits);
}

async function openWithVaultKey(
  database: VaultDatabase,
  row: VaultRow,
  vaultKey: Uint8Array<ArrayBuffer>,
  subject: string,
  databaseName: string,
  watchCommits: boolean
): Promise<VaultHandle> {
  try {
    const key = await openVaultKey(vaultKey);
    await readVaultRecords(database, row.id, key);
    return new VaultHandle(
      database,
      row.id,
      row.name,
      key,
      vaultKey,
      row.createdAt,
      subject,
      databaseName,
      watchCommits
    );
  } catch (error) {
    vaultKey.fill(0);
    throw error;
  }
}
