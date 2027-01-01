<script lang="ts">
import { Alert, Button, Card, SyncServerSettings } from "@ofsdk/ui";
import { onMount } from "svelte";
import { application } from "$lib/auth/application.svelte";
import { normalizeNodeOrigin } from "$lib/auth/node-origin";
import DeviceSettings from "$lib/devices/DeviceSettings.svelte";
import { roomDatabase } from "$lib/devices/room-vault";
import { isExtension } from "$lib/shared/runtime";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import LinkVault from "$lib/vault/components/LinkVault.svelte";
import SyncStatus from "$lib/vault/components/SyncStatus.svelte";
import { isIdentityDatabaseName } from "$lib/vault/storage/local-databases";
import { LOCAL_IDENTITY_SUBJECT } from "$lib/vault/storage/local-shared-vaults";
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

<svelte:head><title>Sync and devices settings | Password Manager</title></svelte:head>

<div id="devices"><Card>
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
</Card></div>
<div id="sync-server"><SyncServerSettings account={application} normalizeOrigin={normalizeNodeOrigin} signedIn={application.isSignedIn} showAdvanced={isExtension}>
  <SyncStatus compact={false} />
  {#if !application.isSignedIn}
    <p class="text-sm text-muted-foreground">Signing in does not upload your local vault. To sync it, link it to your account.</p>
  {/if}
  {#each Object.entries(application.syncErrors) as [database, error] (database)}
    {@const label = vaultLabel(database)}
    <Alert tone="danger">
      {#if isIdentityDatabaseName(database)}
        Account sync stopped. {error}
      {:else}
        {label ? `${label}: ` : ""}Server sync stopped. {error} Your edits stay on this device.
      {/if}
    </Alert>
  {/each}
</SyncServerSettings></div>
{#if vaultData?.subject === LOCAL_IDENTITY_SUBJECT && application.isAuthenticated}
	<div id="link-vault"><LinkVault label={vaultLabel(vaultData.vault.databaseName)} /></div>
{/if}
