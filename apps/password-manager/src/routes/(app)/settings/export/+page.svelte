<script lang="ts">
import { resolve } from "$app/paths";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import BitwardenTransfer from "$lib/vault/import/BitwardenTransfer.svelte";

let vault = $derived(vaultStateModule.vaultData?.vault);
</script>

<svelte:head><title>Export vault | Password Manager</title></svelte:head>

<div class="grid gap-4">
	<a class="w-fit underline" href={resolve("/settings")}>Back to settings</a>
	{#if vault}
		{#key vault}<BitwardenTransfer {vault} mode="export" />{/key}
	{:else}
		<p>Unlock a vault to export its items.</p>
		<a class="w-fit underline" href={resolve("/")}>Back to vault selector</a>
	{/if}
</div>
