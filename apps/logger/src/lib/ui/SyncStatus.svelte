<script lang="ts">
	import { SyncStatus } from "@ofsdk/ui";
	import { application } from "$lib/auth/application.svelte";

	let { compact = false }: { compact?: boolean } = $props();
</script>

<SyncStatus
	{compact}
	direct={application.deviceStatus}
	cloud={application.syncStatus}
	cloudError={compact ? application.syncError : undefined}
	parts={compact ? undefined : application.syncParts}
	directActive={application.usesDevices}
	cloudActive={!application.usesDevices && application.isAuthenticated}
/>
