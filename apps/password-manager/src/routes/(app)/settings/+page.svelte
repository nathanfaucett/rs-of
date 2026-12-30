<script lang="ts">
import { Lock } from "@lucide/svelte";
import { Alert, Button, buttonVariants, Card, PageHeader, SyncServerSettings } from "@ofsdk/ui";

import { resolve } from "$app/paths";
import { application } from "$lib/auth/application.svelte";
import { normalizeNodeOrigin } from "$lib/auth/node-origin";
import DeviceSettings from "$lib/devices/DeviceSettings.svelte";
import { isExtension } from "$lib/shared/runtime";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import AccountVaultSettings from "$lib/vault/components/AccountVaultSettings.svelte";
import MemberManagement from "$lib/vault/components/MemberManagement.svelte";
import SyncStatus from "$lib/vault/components/SyncStatus.svelte";
import LockSettingsControl from "$lib/vault/LockSettings.svelte";
import { accountVault } from "$lib/vault/storage/account-vaults";

let vaultData = $derived(vaultStateModule.vaultData);
</script>

<svelte:head><title>Settings | Password Manager</title></svelte:head>

<div class="min-w-0">
	<div class="grid w-full min-w-0  gap-6">
		<PageHeader title="Settings" description="Manage vault protection and direct device sync." />
		<Card><DeviceSettings /></Card>
		<SyncServerSettings account={application} normalizeOrigin={normalizeNodeOrigin} signedIn={application.isSignedIn} showAdvanced={isExtension}>
		  <SyncStatus />
		  {#if !application.isSignedIn}
		    <p class="text-sm text-muted-foreground">Signing in does not upload your local vault. To sync it, link it to your account.</p>
		  {/if}
		  {#if isExtension && application.isSignedIn}
		    <p role="status">Storage sync: {application.syncStatus}</p>
		  {/if}
		  {#if isExtension}
		    {#each Object.entries(application.syncErrors) as [database, failure] (database)}
		      <Alert tone="danger">{failure}</Alert>
		    {/each}
		  {/if}
		</SyncServerSettings>
		{#if vaultStateModule.profileUnlocked && (!isExtension || vaultData)}
			<AccountVaultSettings subject={vaultData?.subject} />
		{/if}
		{#if vaultData}
			<Card title="Automatic lock">
				<LockSettingsControl settings={vaultData.lockSettings} onsave={vaultStateModule.saveLockSettings} />
			</Card>

			{#if isExtension || accountVault(vaultData.vault.databaseName)}
				<MemberManagement />
			{/if}

			<Card title="Session" description="Lock the vault now. You will need your master password to unlock it again.">
				<Button variant="danger" size="md" class="w-fit items-center gap-2" type="button" onclick={() => void vaultStateModule.lockVault()}>
					<Lock class="h-4 w-4" aria-hidden="true" />
					Lock vault
				</Button>
			</Card>
		{:else}
			<div><a class={buttonVariants({ variant: "secondary", size: "md" })} href={resolve("/")}>Back to vault selector</a></div>
		{/if}
	</div>
</div>
