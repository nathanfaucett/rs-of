<script lang="ts">
	import { SyncStatus } from "@ofsdk/ui";
	import { resolve } from "$app/paths";
	import { application } from "$lib/auth/application.svelte";

	/** Navigation shows the open vault in one status. Settings shows both channels of this profile. */
	let { compact = true, showDevices = false }: { compact?: boolean; showDevices?: boolean } = $props();

	const channels = $derived(application.syncChannels(compact ? "vault" : "profile"));
</script>

<SyncStatus
	href={compact ? resolve("/settings") : undefined}
	direct={application.deviceStatus}
	cloud={application.syncStatus}
	directActive={channels?.devices}
	cloudActive={channels?.server}
	checking={!channels}
	devices={showDevices && channels?.devices ? application.approvedDevices : undefined}
/>
