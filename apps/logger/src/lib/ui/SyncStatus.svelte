<script lang="ts">
	import { SyncStatus } from "@ofsdk/ui";
	import { application } from "$lib/auth/application.svelte";

	let { compact = false }: { compact?: boolean } = $props();
	const direct = $derived(application.syncMode?.kind === "direct");
</script>

<SyncStatus
	{compact}
	direct={application.directStatus}
	cloud={application.syncStatus}
	directActive={direct}
	cloudActive={!direct && application.isAuthenticated}
	files={direct ? application.directImageStatus : application.imageSyncStatus}
	filesActive={direct || application.isAuthenticated}
/>
