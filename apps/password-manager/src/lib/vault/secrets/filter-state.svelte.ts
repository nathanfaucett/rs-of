import type { VaultHandleLike } from "$lib/vault/types";
import type { ItemSort, ItemTypeFilter } from "./search";

export interface FilterState {
  searchText: string;
  /** A folder ID, "all", or "unfiled". */
  folder: string;
  itemType: ItemTypeFilter;
  favoritesOnly: boolean;
  sort: ItemSort;
}

export function createFilterState(initial?: Partial<FilterState>) {
  let searchText = $state(initial?.searchText ?? "");
  let folder = $state(initial?.folder ?? "all");
  let itemType = $state<ItemTypeFilter>(initial?.itemType ?? "all");
  let favoritesOnly = $state(initial?.favoritesOnly ?? false);
  let sort = $state<ItemSort>(initial?.sort ?? "favorites");

  function clearFilters() {
    searchText = "";
    folder = "all";
    itemType = "all";
    favoritesOnly = false;
    sort = "favorites";
  }

  return {
    get searchText() {
      return searchText;
    },
    set searchText(v: string) {
      searchText = v;
    },
    get folder() {
      return folder;
    },
    set folder(v: string) {
      folder = v;
    },
    get itemType() {
      return itemType;
    },
    set itemType(v: ItemTypeFilter) {
      itemType = v;
    },
    get favoritesOnly() {
      return favoritesOnly;
    },
    set favoritesOnly(v: boolean) {
      favoritesOnly = v;
    },
    get sort() {
      return sort;
    },
    set sort(v: ItemSort) {
      sort = v;
    },
    /** The number of filters that hide items. Search and sort show their own state. */
    get activeCount() {
      return [folder !== "all", itemType !== "all", favoritesOnly].filter(Boolean).length;
    },
    clearFilters,
  };
}

const unlockedFilters = new WeakMap<VaultHandleLike, ReturnType<typeof createFilterState>>();

/** The filters of an unlocked vault. Each unlock makes a new handle, so lock discards them. */
export function vaultFilters(vault: VaultHandleLike) {
  let filters = unlockedFilters.get(vault);
  if (!filters) {
    filters = createFilterState();
    unlockedFilters.set(vault, filters);
  }
  return filters;
}
