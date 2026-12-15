/** Test-only helpers for the encrypted backup suite. */

interface BackupPayload {
  [key: string]: unknown;
  protectedKey: Record<string, unknown>;
  identity: Record<string, unknown>;
}

export function tamper(backup: string, change: (payload: BackupPayload) => void): string {
  const payload = JSON.parse(backup) as BackupPayload;
  change(payload);
  return JSON.stringify(payload);
}

export function backupLengthOf(backup: string): number {
  return backup.length;
}
