<script lang="ts" module>
	import { deviceSettingsCopy } from "@ofsdk/ui";
</script>

<script lang="ts">
	import { Button, DeviceSettings } from "@ofsdk/ui";
	import { resolve } from "$app/paths";
	import { env } from "$env/dynamic/public";
	import { application } from "$lib/auth/application.svelte";
	import { notifications } from "$lib/state/notifications.svelte";

const loggerDeviceCopy = {
	...deviceSettingsCopy,
	newChainText: "This leaves the current Room and stops sync with devices that stay in it. Local Logs, images, and device approvals are kept. This does not erase data on other devices.",
	resetChainText: "This removes the Room binding from this browser profile. You can create a Room or join one with a sync code again. Local Logs, images, device approvals, and the data on every device stay as they are.",
};
</script>

{#if application.roomNeedsRepair}
	<p role="status" class="text-sm">{application.syncMode?.phrase
		? "Room code saved. Sync setup is incomplete. Retry to use the saved code."
		: "Device sync setup is incomplete. Local data is still available."}</p>
	<Button variant="secondary" onclick={application.retryRoom}>Retry device sync setup</Button>
{/if}

<DeviceSettings
	settingsPath={resolve("/settings")}
	mode={application.syncMode}
	authenticated={application.isAuthenticated}
	directStatus={application.directStatus}
	directSession={application.directSession}
	unifiedOrigin={env["PUBLIC_UNIFIED_ORIGIN"]}
	copy={loggerDeviceCopy}
	roomCode={application.syncMode?.phrase}
	saveSettings={application.saveSettings}
	allowSync={application.allowDirect}
	notify={(message, tone) => notifications.add(message, tone)}
	startNewChain={application.startNewChain}
	resetSyncChain={application.resetSyncChain}
/>
