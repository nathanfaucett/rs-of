import type { Folder, ItemMutation, ItemSnapshot, MutationProgress } from "$lib/vault/folder";
import type { LockSettings } from "$lib/vault/lock";
import type { Secret } from "$lib/vault/secrets/secret";

export interface VaultHandleLike {
  /** Unique vault identifier */
  readonly id: string;

  /** Public vault name. This handle provides it while unlocked. */
  readonly name: string;

  /** The local database that holds this vault. A local choice, not part of the synced identity. */
  readonly databaseName: string;

  /** Commit notifications for this vault's local database, while unlocked. */
  onCommit(listener: () => void): () => void;

  /** Load all secrets in the vault */
  loadSecrets(): Promise<Secret[]>;

  /** Load all folders in the vault */
  loadFolders(): Promise<Folder[]>;

  /** Read current items snapshot (secrets + folders) */
  readItems(): Promise<ItemSnapshot>;

  /** Discard cached decrypted items after a committed database change. */
  invalidateItemsCache(): void;

  /** Prepare items for editing (same as readItems for now) */
  prepareItems(): Promise<ItemSnapshot>;

  /** Apply mutations to items in one local batch. Only a handle in this realm reports progress. */
  mutateItems(mutation: ItemMutation, onProgress?: MutationProgress): Promise<void>;

  /** Create a new folder */
  createFolder(name: string): Promise<Folder>;

  /** Rename a folder */
  renameFolder(folderId: string, name: string): Promise<void>;

  /** Move items to a folder */
  moveItems(itemIds: string[], folderId: string | null): Promise<void>;

  /** Delete a folder */
  deleteFolder(folderId: string): Promise<void>;

  /** Decrypt a secret's plaintext */
  decryptSecret(secret: Secret): Promise<string>;

  /** Encrypt and store a plaintext secret */
  encryptAndStore(plaintext: string): Promise<Secret>;

  /** Wrap this vault's key for one member, with the vault context, while unlocked. */
  wrapVaultKey(memberPublicKey: string): Promise<string>;

  /** Delete a secret */
  deleteSecret(id: string): Promise<void>;

  /** Verify the password for this unlocked handle. Reject on failure. Does not unlock or write. */
  confirmMasterPassword(password: string): Promise<void>;

  /** Load lock settings */
  loadLockSettings(): Promise<LockSettings>;

  /** Save lock settings */
  saveLockSettings(settings: LockSettings): Promise<LockSettings>;

  /** Change the master password without re-encrypting vault records. */
  rewrapMasterPassword(currentPassword: string, newPassword: string): Promise<void>;

  /** Fill a login in the active tab, when this handle belongs to the extension. */
  quickFill?(itemId: string): Promise<void>;

  /** Close the vault and discard its unlocked key */
  close(): Promise<void>;
}

export type { Folder, ItemMutation, ItemSnapshot, LockSettings, MutationProgress, Secret };
