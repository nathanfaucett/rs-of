<script lang="ts">
	import { SyncStatus } from "@ofsdk/ui";
	import { application } from "$lib/auth/application.svelte";
</script>

<div class="border-t border-border px-3 py-3">
	<SyncStatus compact direct={application.directStatus} cloud={application.syncStatus} directActive={application.syncMode?.kind === "direct"} cloudActive={application.isAuthenticated} />
</div>
