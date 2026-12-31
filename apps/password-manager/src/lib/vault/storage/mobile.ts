import type { Database, HistoryRecord } from "@ofsdk/sql";
import { app } from "$lib/app";
import type { VaultHandle } from "../encrypted-vault";
import { snapshot } from "./autofill";

type Bridge = (revision: string, encrypted?: string) => Promise<void>;
const bridge = (globalThis as typeof globalThis & { updateAutofill?: Bridge }).updateAutofill;
const ownerKey = app.name("autofill-vault");
let revision: string;
let pending = Promise.resolve();

/** The vault database that the last snapshot came from. */
export function autofillVault(): string | null {
  return bridge ? localStorage.getItem(ownerKey) : null;
}

export async function invalidateAutofill() {
  if (!bridge) return;
  const next = crypto.randomUUID();
  revision = next;
  pending = pending.catch(() => {}).then(() => bridge(next));
  await pending;
  return next;
}

/** Sync validates every exchange. Only a merge that changes local data makes a snapshot stale. */
export async function invalidateMergedAutofill(
  database: Database,
  stage: Database,
  records: readonly HistoryRecord[]
) {
  if (!bridge) return;
  const merged = await database.stageHistory(stage, records);
  try {
    const [before, after] = await Promise.all([
      database.historyRevision(),
      merged.historyRevision(),
    ]);
    if (String(before) !== String(after)) await invalidateAutofill();
  } finally {
    merged.close();
  }
}

/** Replaces the snapshot when the new one is ready. Writers must invalidate it before a change. */
export async function refreshAutofill(handle: VaultHandle, password?: CryptoKey) {
  if (!bridge || !password) return;
  const started = crypto.randomUUID();
  revision = started;
  const encrypted = await snapshot(password, await handle.loadSecrets());
  if (revision !== started) return;
  const next = await invalidateAutofill();
  if (!next || revision !== next) return;
  localStorage.setItem(ownerKey, handle.databaseName);
  return bridge(next, encrypted);
}
