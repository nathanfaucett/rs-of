import type { VaultHandle } from "../encrypted-vault";
import { snapshot } from "./autofill";

type Bridge = (revision: string, encrypted?: string) => Promise<void>;
const bridge = (globalThis as typeof globalThis & { updateAutofill?: Bridge }).updateAutofill;
let revision: string;
let pending = Promise.resolve();

export async function invalidateAutofill() {
  if (!bridge) return;
  const next = crypto.randomUUID();
  revision = next;
  pending = pending.catch(() => {}).then(() => bridge(next));
  await pending;
  return next;
}

export async function refreshAutofill(handle: VaultHandle, password?: CryptoKey) {
  if (!bridge) return;
  const next = await invalidateAutofill();
  if (!password || !next || revision !== next) return;
  const items = await handle.loadSecrets();
  if (revision !== next) return;
  const encrypted = await snapshot(password, items);
  if (revision === next) return bridge(next, encrypted);
}
