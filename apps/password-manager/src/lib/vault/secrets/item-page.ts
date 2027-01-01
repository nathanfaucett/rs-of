import { resolve } from "$app/paths";
import { notifications } from "$lib/shared/state/notifications.svelte";

export const ITEM_PARAMETER = "item";

/** The vault page address with this item open. */
export function itemPage(id: string): string {
  return `${resolve("/vault")}?${new URLSearchParams({ [ITEM_PARAMETER]: id })}`;
}

export function reportMissingItem(): void {
  notifications.add("Item not found", "It is not in this vault, or it is in Trash.", "error");
}
