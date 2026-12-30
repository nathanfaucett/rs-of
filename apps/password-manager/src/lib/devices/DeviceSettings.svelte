<script lang="ts">
	import { DeviceSettings } from "@ofsdk/ui";
	import { resolve } from "$app/paths";
	import { env } from "$env/dynamic/public";
	import { application } from "$lib/auth/application.svelte";
	import { notifications } from "$lib/shared/state/notifications.svelte";
	import { saveDeviceSettings } from "./vault-binding";

	let { database, label }: { database: string; label: string | undefined } = $props();
	const roomScope = $derived(label ? `Room vault: ${label}.` : application.syncMode ? "Room vault name unavailable." : "This Room will use the default vault.");
</script>

<DeviceSettings
	settingsPath={resolve("/settings")}
	mode={application.syncMode}
	serverSyncNotice={`${roomScope} Existing Storage sync stays active. The Room exchanges this vault’s encrypted history with approved devices.`}
	directStatus={application.directStatus}
	directSession={application.directSession}
	unifiedOrigin={env["PUBLIC_UNIFIED_ORIGIN"]}
	saveSettings={saveDeviceSettings}
	allowSync={(roomId, _code, createdHere) => application.allowDirect(roomId, createdHere, database)}
	notify={(message, tone) => notifications.add(message, tone)}
	startNewChain={() => application.startNewChain()}
	resetSyncChain={() => application.resetSyncChain()}
/>
