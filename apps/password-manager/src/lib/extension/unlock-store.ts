import * as v from "valibot";

const UnlockKey = "vault-unlock";
const Capability = v.strictObject({
  unlockId: v.string(),
  profileKey: v.string(),
  active: v.nullable(
    v.strictObject({
      vaultId: v.string(),
      databaseName: v.string(),
      key: v.string(),
    })
  ),
  deadline: v.nullable(v.pipe(v.number(), v.safeInteger())),
});
export type UnlockCapability = v.InferOutput<typeof Capability>;

// Chrome restricts storage.session to trusted extension contexts by default.
export async function readUnlock(): Promise<UnlockCapability | undefined> {
  const saved = (await chrome.storage.session.get(UnlockKey))[UnlockKey];
  if (saved === undefined) return;
  return v.parse(Capability, saved);
}

export function writeUnlock(value: UnlockCapability | null): Promise<void> {
  return value
    ? chrome.storage.session.set({ [UnlockKey]: value })
    : chrome.storage.session.remove(UnlockKey);
}
