<script lang="ts">
	import { SyncStatus } from "@ofsdk/ui";
	import { resolve } from "$app/paths";
	import { application } from "$lib/auth/application.svelte";
	import { isExtension } from "$lib/shared/runtime";
	import { vaultStateModule } from "$lib/shared/state/vault.svelte";
	import { LOCAL_IDENTITY_SUBJECT } from "$lib/vault/storage/local-shared-vaults";

	/** Navigation shows the open vault in one status. Settings shows both channels of this profile. */
	let { compact = true, showDevices = false }: { compact?: boolean; showDevices?: boolean } = $props();

	const open = $derived(compact ? vaultStateModule.vaultData : undefined);
	const usesDevices = $derived(
		open ? application.roomDatabase === open.vault.databaseName : application.roomDatabase !== undefined
	);
	// The extension syncs every vault after sign-in. The web app syncs only account vaults.
	const usesServer = $derived(
		open && !isExtension ? open.subject !== LOCAL_IDENTITY_SUBJECT : application.isSignedIn
	);
</script>

<SyncStatus
	href={compact ? resolve("/settings") : undefined}
	direct={application.deviceStatus}
	cloud={application.syncStatus}
	directActive={usesDevices}
	cloudActive={usesServer}
	devices={showDevices && usesDevices ? application.approvedDevices : undefined}
/>
