<script lang="ts">
import { Alert } from "@ofsdk/ui";
import { application } from "$lib/auth/application.svelte";

import { vaultStateModule } from "$lib/shared/state/vault.svelte";

import LocalSecretEditor from "$lib/vault/secrets/components/LocalSecretEditor.svelte";
import { vaultFilters } from "$lib/vault/secrets/filter-state.svelte";

let vaultData = $derived(vaultStateModule.vaultData);
</script>

<svelte:head><title>Items | Password Manager</title></svelte:head>

<div class="relative flex h-full min-w-0 flex-col">
	{#if vaultData}
		<h1 class="sr-only">Vault items</h1>
		{#if application.syncError}
			<Alert tone="danger" title="The server refused this change"
				>{application.syncError} Your edit stays in this vault on this device, but the shared copy does not have it.</Alert
			>
		{/if}
		<div class="min-h-0 min-w-0 flex-1 overflow-hidden">
				{#key vaultData.vault}
					<LocalSecretEditor
						vault={vaultData.vault}
						filters={vaultFilters(vaultData.vault)}
					/>
				{/key}
		</div>
	{/if}
</div>
