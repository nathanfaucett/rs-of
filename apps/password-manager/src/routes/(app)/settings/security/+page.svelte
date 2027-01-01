<script lang="ts">
	import { Lock } from "@lucide/svelte";
	import { Button, Card } from "@ofsdk/ui";
	import { isExtension } from "$lib/shared/runtime";
	import { vaultStateModule } from "$lib/shared/state/vault.svelte";
	import ChangeMasterPassword from "$lib/vault/components/ChangeMasterPassword.svelte";
	import LockSettingsControl from "$lib/vault/LockSettings.svelte";

	const vaultData = $derived(vaultStateModule.vaultData);
</script>

<svelte:head><title>Security settings | Password Manager</title></svelte:head>

{#if vaultData}
	<Card title="Automatic lock">
		<LockSettingsControl settings={vaultData.lockSettings} onsave={vaultStateModule.saveLockSettings} />
	</Card>
{:else}
	<Card title="Automatic lock">
		<p>Unlock and open a vault to change these settings.</p>
	</Card>
{/if}
{#if vaultStateModule.profileUnlocked && (!isExtension || vaultData)}
	<ChangeMasterPassword />
{/if}
{#if vaultData}
	<Card title="Session" description="Lock the vault now. You will need your master password to unlock it again.">
		<Button variant="secondary" size="md" class="w-fit" type="button" onclick={() => void vaultStateModule.lockVault()}>
			<Lock class="size-4" aria-hidden="true" />
			Lock vault
		</Button>
	</Card>
{/if}
