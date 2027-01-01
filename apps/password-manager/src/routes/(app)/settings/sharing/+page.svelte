<script lang="ts">
	import { Alert, Card } from "@ofsdk/ui";
	import { onMount } from "svelte";
	import { resolve } from "$app/paths";
	import { application } from "$lib/auth/application.svelte";
	import { vaultStateModule } from "$lib/shared/state/vault.svelte";
	import MemberManagement from "$lib/vault/components/MemberManagement.svelte";
	import SharedVaultInvites from "$lib/vault/components/SharedVaultInvites.svelte";
	import ProtectedValue from "$lib/vault/secrets/components/ProtectedValue.svelte";
	import { LOCAL_IDENTITY_SUBJECT, readSharedVaultBinding } from "$lib/vault/storage/local-shared-vaults";
	import type { VaultIdentity } from "$lib/vault/vault";

	let vaults = $state.raw<VaultIdentity[]>();

	async function refresh() {
		vaults = await vaultStateModule.refreshVaults().catch(() => vaults);
	}

	onMount(() => {
		void refresh();
		return vaultStateModule.subscribeToCommits(() => void refresh());
	});

	const databaseName = $derived(vaultStateModule.vaultData?.vault.databaseName);
	const linked = $derived(vaultStateModule.vaultData?.subject !== LOCAL_IDENTITY_SUBJECT);
</script>

<svelte:head><title>Sharing settings | Password Manager</title></svelte:head>

{#snippet syncLink()}
	<a class="font-medium text-primary underline-offset-4 hover:underline" href={resolve("/settings")}>Open Sync and devices</a>
{/snippet}

{#if application.isAuthenticated && application.subject}
	<Card title="Receive a shared vault" description="Send your sharing ID to the vault owner. It is not a secret. The owner uses it to invite you.">
		<ProtectedValue label="Your sharing ID" value={application.subject} protected={false} />
	</Card>
	{#if vaults}<SharedVaultInvites {vaults} />{/if}
{/if}

{#if !databaseName}
	<Card title="Share a vault"><p>Unlock and open the vault you want to share.</p></Card>
{:else if !application.isAuthenticated}
	<Card title="Share a vault"><p>Sign in to your server before you share this vault. {@render syncLink()}</p></Card>
{:else if !linked}
	<Card title="Share a vault"><p>Link this vault to your account before you share it. {@render syncLink()}</p></Card>
{:else}
	{#await readSharedVaultBinding(databaseName)}
		<p role="status">Checking who owns this vault…</p>
	{:then received}
		{#if received}
			<Card title="Share a vault"><p>Another person shared this vault with you. Only its owner can invite people.</p></Card>
		{:else}
			<MemberManagement />
		{/if}
	{:catch}
		<Alert tone="danger">Could not check who owns this vault. Reload the page to try again.</Alert>
	{/await}
{/if}
