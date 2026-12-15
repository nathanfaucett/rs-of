import type { VaultIdentity } from "./storage/VaultRegistry";

export const BACKUP_MAX_BYTES = 16 * 1024 * 1024;
export const BACKUP_UNAVAILABLE =
  "Encrypted backup is not available for this vault format yet. Keep your vault data and any existing backups.";

export interface BackupRestore {
  readonly id: string;
  readonly label: string;
  readonly recordCount: number;
  restore(): Promise<VaultIdentity>;
}

export async function prepareBackupRestore(
  _password: string,
  _backup: string
): Promise<BackupRestore> {
  throw new Error(BACKUP_UNAVAILABLE);
}
