<script lang="ts">
import { FolderKanban, Funnel, Grid, HardDrive, Key, Star, X } from "@lucide/svelte";
import { Button, Card, Checkbox, FormField, Select } from "@ofsdk/ui";

import type { ItemSort, ItemTypeFilter } from "$lib/vault/secrets/search";

interface Props {
	folders: { id: string; label: string }[];
	folderFilter: string;
	searchText: string;
	itemType: ItemTypeFilter;
	favoritesOnly: boolean;
	sort: ItemSort;
	onFolderFilterChange: (id: string) => void;
	onItemTypeChange: (v: ItemTypeFilter) => void;
	onFavoritesOnlyChange: (v: boolean) => void;
	onSortChange: (v: ItemSort) => void;
	onClearFilters: () => void;
}

let {
	folders,
	folderFilter,
	searchText,
	itemType,
	favoritesOnly,
	sort,
	onFolderFilterChange,
	onItemTypeChange,
	onFavoritesOnlyChange,
	onSortChange,
	onClearFilters
}: Props = $props();

const typeFilters = $derived<{ value: ItemTypeFilter; label: string; icon: typeof Grid }[]>([
	{ value: "all", label: "All types", icon: Grid },
	{ value: "login", label: "Logins", icon: Key },
	{ value: "secureNote", label: "Secure notes", icon: HardDrive }
]);

const sortOptions = $derived([
	{ value: "favorites", label: "Favorites first" },
	{ value: "nameAsc", label: "Name (A–Z)" },
	{ value: "nameDesc", label: "Name (Z–A)" },
	{ value: "updatedDesc", label: "Recently updated" },
	{ value: "createdDesc", label: "Recently created" }
]);

const hasActiveFilters = $derived(searchText || folderFilter !== "all" || itemType !== "all" || favoritesOnly || sort !== "favorites");

const folderChoices = $derived([
	{ id: "all", label: "All items", icon: FolderKanban },
	{ id: "unfiled", label: "Unfiled", icon: FolderKanban },
	...folders
]);

</script>

{#snippet filterRow(pressed: boolean, onclick: () => void, label: string, icon?: Snippet, checked?: boolean)}
	<button
		class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-sm text-foreground transition-colors hover:bg-accent hover:text-accent-foreground aria-pressed:bg-accent aria-pressed:text-accent-foreground"
		type="button"
		{onclick}
		aria-pressed={pressed}
	>
		{#if icon}{@render icon()}{/if}
		<span class="min-w-0 flex-1 truncate">{label}</span>
		{#if checked}<span class="text-primary" aria-hidden="true">✓</span>{/if}
	</button>
{/snippet}

<nav aria-label="Filters" class="hidden w-full min-w-0 lg:block">
	<Card title="Filters">
		{#snippet actions()}
			{#if hasActiveFilters}
				<Button variant="ghost" size="sm" type="button" aria-label="Clear filters" onclick={onClearFilters}>
					<X class="size-3.5" />
					Clear
				</Button>
			{/if}
		{/snippet}

		<div class="flex flex-col gap-5">
			<section aria-label="Folders" class="flex flex-col gap-1">
				<h3 class="px-2 text-xs font-medium text-muted-foreground">Folders</h3>
				<div class="flex max-h-48 flex-col gap-0.5 overflow-y-auto">
					{#each folderChoices as folder (folder.id)}
						{@render filterRow(
							folderFilter === folder.id,
							() => onFolderFilterChange(folder.id),
							folder.label,
							folderIcon,
							folderFilter === folder.id
						)}
					{/each}
					{#if folders.length === 0}
						<p class="px-2 py-1 text-xs text-muted-foreground">No folders yet</p>
					{/if}
				</div>
			</section>

			<section aria-label="Item types" class="flex flex-col gap-1">
				<h3 class="px-2 text-xs font-medium text-muted-foreground">Item types</h3>
				<div class="flex flex-col gap-0.5">
					{#each typeFilters as filter (filter.value)}
						<label class="flex w-full cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 text-sm text-foreground transition-colors hover:bg-accent hover:text-accent-foreground" for={`item-type-${filter.value}`}>
							<input
								id={`item-type-${filter.value}`}
								type="radio"
								name="item-type"
								value={filter.value}
								checked={itemType === filter.value}
								onchange={() => onItemTypeChange(filter.value)}
								class="size-4 shrink-0 cursor-pointer accent-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2"
							/>
							<span class="flex size-5 items-center justify-center">
								<filter.icon class="size-4" />
							</span>
							<span class="truncate">{filter.label}</span>
						</label>
					{/each}
				</div>
			</section>

			<section aria-label="Favorites" class="flex flex-col gap-1">
				<label class="flex w-full cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 text-sm text-foreground transition-colors hover:bg-accent hover:text-accent-foreground" for="favorites-only">
					<Checkbox
						id="favorites-only"
						checked={favoritesOnly}
						onCheckedChange={(checked) => onFavoritesOnlyChange(checked === true)}
					/>
					<Star class={["size-4 shrink-0", { "fill-primary text-primary": favoritesOnly }]} />
					<span class="truncate">Favorites only</span>
				</label>
			</section>

			<FormField label="Order by">
				{#snippet children(control)}
					<Select
						{...control}
						value={sort}
						onchange={(e) => onSortChange(e.currentTarget.value as ItemSort)}
					>
						{#each sortOptions as option (option.value)}
							<option value={option.value}>{option.label}</option>
						{/each}
					</Select>
				{/snippet}
			</FormField>
		</div>
	</Card>
</nav>

{#snippet folderIcon()}
	<span class="flex size-5 shrink-0 items-center justify-center text-muted-foreground">
		<FolderKanban class="size-4" />
	</span>
{/snippet}
