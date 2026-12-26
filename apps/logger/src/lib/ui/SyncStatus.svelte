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
	cloudError={application.syncError}
	directActive={direct}
	cloudActive={!direct && application.isAuthenticated}
/>
