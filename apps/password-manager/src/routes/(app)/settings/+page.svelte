<script lang="ts">
import { Lock } from "@lucide/svelte";
import { Alert, Button, buttonVariants, Card, PageHeader, SyncServerSettings } from "@ofsdk/ui";
import { onMount } from "svelte";
import { resolve } from "$app/paths";
import { application } from "$lib/auth/application.svelte";
import { normalizeNodeOrigin } from "$lib/auth/node-origin";
import DeviceSettings from "$lib/devices/DeviceSettings.svelte";
import { roomDatabase } from "$lib/devices/room-vault";
import { isExtension } from "$lib/shared/runtime";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import AccountVaultSettings from "$lib/vault/components/AccountVaultSettings.svelte";
import MemberManagement from "$lib/vault/components/MemberManagement.svelte";
import SyncStatus from "$lib/vault/components/SyncStatus.svelte";
import LockSettingsControl from "$lib/vault/LockSettings.svelte";
import { accountVault } from "$lib/vault/storage/account-vaults";
import { isIdentityDatabaseName } from "$lib/vault/storage/local-databases";
import type { VaultIdentity } from "$lib/vault/vault";

const vaultData = $derived(vaultStateModule.vaultData);
let vaults = $state<VaultIdentity[]>();
let loadFailed = $state(false);
let revision = 0;

async function refresh() {
  const request = ++revision;
  loadFailed = false;
  try {
    const list = await vaultStateModule.refreshVaults();
    if (request === revision) vaults = list;
  } catch {
    if (request === revision) loadFailed = true;
  }
}

onMount(() => {
  void refresh();
  return vaultStateModule.subscribeToCommits(refresh);
});

const available = $derived(vaults?.filter(vaultStateModule.canOpenVault) ?? []);
const selected = $derived(roomDatabase(application.roomDatabase, vaultData?.vault.databaseName, available, isExtension));

let accountOwned = $state(false);
$effect(() => {
  const name = vaultData?.vault.databaseName;
  let current = true;
  void (name ? accountVault(name) : Promise.resolve(undefined)).then((binding) => {
    if (current) accountOwned = binding !== undefined;
  });
  return () => { current = false; };
});

function vaultLabel(database: string) {
  const open = vaultData?.vault;
  const vault = available.find(v => v.databaseName === database);
  const label = vault?.label ?? (open?.databaseName === database ? open.name : undefined);
  const id = vault?.id ?? open?.id;
  if (label && id && available.some(other => other.id !== id && other.label === label)) {
    return `${label} (ID: ${id})`;
  }
  return label;
}
</script>

<svelte:head><title>Settings | Password Manager</title></svelte:head>

<div class="min-w-0">
	<div class="grid w-full min-w-0  gap-6">
		<PageHeader title="Settings" description="Manage vault protection and direct device sync." />
		<Card>
			{#if loadFailed}
				<Alert tone="warning">Could not check which vault will sync.</Alert>
				<Button variant="secondary" onclick={refresh}>Retry vault list</Button>
			{:else if !vaults}
				<p role="status">Checking vaults…</p>
			{:else if !selected}
				<p>Unlock the vault you want to pair first.</p>
			{:else}
				<DeviceSettings database={selected} label={vaultLabel(selected)} />
			{/if}
		</Card>
		<SyncServerSettings account={application} normalizeOrigin={normalizeNodeOrigin} signedIn={application.isSignedIn} showAdvanced={isExtension}>
		  <SyncStatus compact={false} />
		  {#if !application.isSignedIn}
		    <p class="text-sm text-muted-foreground">Signing in does not upload your local vault. To sync it, link it to your account.</p>
		  {/if}
		  {#if isExtension && application.isSignedIn}
		    <p role="status">Storage sync: {application.syncStatus}</p>
		  {/if}
		  {#each Object.keys(application.syncErrors) as database (database)}
		    {@const label = vaultLabel(database)}
		    <Alert tone="danger">
		      {#if isIdentityDatabaseName(database)}
		        Account identity sync stopped.
		      {:else if label}
		        {label}: Storage sync stopped. Saved edits remain on this device.
		      {:else}
		        Storage sync stopped.
		      {/if}
		      Check your connection and account access, then sign in again.
		    </Alert>
		  {/each}
		</SyncServerSettings>
		{#if vaultStateModule.profileUnlocked && (!isExtension || vaultData)}
			<AccountVaultSettings subject={vaultData?.subject} label={vaultData && vaultLabel(vaultData.vault.databaseName)} />
		{/if}
		{#if vaultData}
			<Card title="Automatic lock">
				<LockSettingsControl settings={vaultData.lockSettings} onsave={vaultStateModule.saveLockSettings} />
			</Card>

			{#if isExtension || accountOwned}
				<MemberManagement />
			{/if}

			<Card title="Session" description="Lock the vault now. You will need your master password to unlock it again.">
				<Button variant="destructive" size="md" class="w-fit items-center gap-2" type="button" onclick={() => void vaultStateModule.lockVault()}>
					<Lock class="h-4 w-4" aria-hidden="true" />
					Lock vault
				</Button>
			</Card>
		{:else}
			<div><a class={buttonVariants({ variant: "secondary", size: "md" })} href={resolve("/")}>Back to vault selector</a></div>
		{/if}
	</div>
</div>
