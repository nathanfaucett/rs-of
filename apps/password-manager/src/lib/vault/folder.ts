import * as v from "valibot";
import { type Secret, SecretSchema } from "./secrets/secret";

export const DAMAGED_VAULT_DATA =
  "Some vault data is damaged, so no items or folders were opened. Do not clear browser data. Lock and open the vault to try again.";

export const FolderSchema = v.strictObject({
  id: v.pipe(v.string(), v.uuid()),
  name: v.pipe(
    v.string(),
    v.check((name) => !!name.trim())
  ),
});
export type Folder = v.InferOutput<typeof FolderSchema>;
export interface ItemSnapshot {
  items: Secret[];
  folders: Folder[];
}
export class StaleItemMutationError extends Error {
  constructor() {
    super("This vault changed. Check the item, then try again.");
  }
}

export interface ItemMutation {
  expectedItems?: { id: string; record: Secret | null }[];
  upsert?: Secret[];
  deleteIds?: string[];
  folders?: Folder[];
  deleteFolderIds?: string[];
}

/** Reports written records. Nothing is stored until the mutation settles. */
export type MutationProgress = (written: number, total: number) => void;

export function validateItemSnapshot(input: ItemSnapshot): ItemSnapshot {
  try {
    const items = v.parse(v.array(SecretSchema), input.items);
    const folders = v.parse(v.array(FolderSchema), input.folders);
    const folderIds = new Set(folders.map((folder) => folder.id));
    if (
      folderIds.size !== folders.length ||
      new Set(items.map((item) => item.id)).size !== items.length ||
      items.some((item) => item.folderId != null && !folderIds.has(item.folderId))
    )
      throw new Error("Invalid identity or membership");
    return { items, folders };
  } catch {
    throw new Error(DAMAGED_VAULT_DATA);
  }
}
