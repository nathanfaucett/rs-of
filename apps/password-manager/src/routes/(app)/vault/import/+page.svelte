<script lang="ts">
import { resolve } from "$app/paths";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import BitwardenTransfer from "$lib/vault/import/BitwardenTransfer.svelte";

let vault = $derived(vaultStateModule.vaultData?.vault);
</script>

<svelte:head><title>Import items | Password Manager</title></svelte:head>

{#if vault}
	<div class="grid gap-4">
		<a class="w-fit underline" href={resolve("/vault")}>Back to vault</a>
		{#key vault}<BitwardenTransfer {vault} mode="import" />{/key}
	</div>
{/if}
