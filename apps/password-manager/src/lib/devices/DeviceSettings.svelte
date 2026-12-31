<script lang="ts">
	import { DeviceSettings } from "@ofsdk/ui";
	import { resolve } from "$app/paths";
	import { application } from "$lib/auth/application.svelte";
	import { notifications } from "$lib/shared/state/notifications.svelte";

	let { database, label }: { database: string; label: string | undefined } = $props();
	const roomScope = $derived(label ? `Room vault: ${label}.` : application.roomDatabase ? "Room vault name unavailable." : "This Room will use the default vault.");
</script>

<DeviceSettings
	sync={application.deviceSync}
	settingsPath={resolve("/settings")}
	serverSyncNotice={`${roomScope} Existing Storage sync stays active. The Room exchanges this vault’s encrypted history with approved devices.`}
	details={database}
	notify={(message, tone) => notifications.add(message, tone)}
/>
