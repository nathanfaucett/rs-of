<script lang="ts">
import { Alert, buttonVariants } from "@ofsdk/ui";
import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { application } from "$lib/auth/application.svelte";
import { isExtension } from "$lib/shared/runtime";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";

import LocalSecretEditor from "$lib/vault/secrets/components/LocalSecretEditor.svelte";
import { createFilterState } from "$lib/vault/secrets/filter-state.svelte";
import FilterSidebar from "../layout/FilterSidebar.svelte";

let itemEditor = $state<ReturnType<typeof LocalSecretEditor>>();

let vaultData = $derived(vaultStateModule.vaultData);
let vaultStatus = $derived(vaultStateModule.state.status);

const filters = createFilterState();

// Redirect to vault selector if vault is not unlocked
$effect(() => {
    if (vaultStatus !== "loading" && vaultStatus !== "select-vault" && !vaultData) {
        void goto(resolve("/"));
    }
});
</script>

<svelte:head><title>Items | Password Manager</title></svelte:head>

<div class="min-w-0">
	{#if vaultData}
		{#if application.syncError}
			<Alert tone="danger" title="The server refused this change"
				>{application.syncError} Your edit stays in this vault on this device, but the shared copy does not have it.</Alert
			>
		{/if}
		{#if !isExtension}
			<div class="mb-4 flex justify-end">
				<a class={buttonVariants({ variant: "secondary" })} href={resolve("/vault/import")}>Import</a>
			</div>
		{/if}
		<div class="mx-auto flex w-full flex-col gap-4 lg:flex-row lg:gap-6">
			<div class="min-w-0 lg:w-64 lg:shrink-0">
				<FilterSidebar
					folders={itemEditor?.folders() ?? []}
					folderFilter={itemEditor?.folderFilter() ?? "all"}
					searchText={filters.searchText}
					itemType={filters.itemType}
					favoritesOnly={filters.favoritesOnly}
					sort={filters.sort}
					onFolderFilterChange={(id) => itemEditor?.setFolderFilter(id)}
					onItemTypeChange={(v) => filters.itemType = v}
					onFavoritesOnlyChange={(v) => filters.favoritesOnly = v}
					onSortChange={(v) => filters.sort = v}
					onClearFilters={() => itemEditor?.clearFilters()}
				/>
			</div>
			<div class="flex-1 min-w-0">
				{#key vaultData.vault}
					<LocalSecretEditor
						bind:this={itemEditor}
						vault={vaultData.vault}
						searchText={filters.searchText}
						itemType={filters.itemType}
						favoritesOnly={filters.favoritesOnly}
						sort={filters.sort}
						onSearchTextChange={(v) => filters.searchText = v}
						onItemTypeChange={(v) => filters.itemType = v}
						onFavoritesOnlyChange={(v) => filters.favoritesOnly = v}
						onSortChange={(v) => filters.sort = v}
						onClearFilters={filters.clearFilters}
					/>
				{/key}
			</div>
		</div>
	{/if}
</div>
