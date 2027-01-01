<script lang="ts">
import { PageHeader } from "@ofsdk/ui";
import { resolve } from "$app/paths";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import BitwardenTransfer from "$lib/vault/import/BitwardenTransfer.svelte";

let vault = $derived(vaultStateModule.vaultData?.vault);
</script>

<svelte:head><title>Export vault | Password Manager</title></svelte:head>

<div class="grid gap-4">
	<a class="w-fit underline" href={resolve("/vault")}>Back to vault</a>
	<PageHeader title="Export vault" description="Transfer personal vault data with Bitwarden files. JSON supports logins, notes, cards, identities, and SSH keys. CSV supports only logins and notes." />
	{#if vault}
		{#key vault}<BitwardenTransfer {vault} mode="export" />{/key}
	{/if}
</div>
