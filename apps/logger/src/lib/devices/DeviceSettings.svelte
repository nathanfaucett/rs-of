<script lang="ts" module>
	import { type DeviceSyncStatus, deviceSettingsCopy } from "@ofsdk/ui";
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
};

const imageStatusText: Record<DeviceSyncStatus, string> = {
	idle: "Image files: Local only",
	connecting: "Image files: Connecting…",
	syncing: "Image files: Synchronizing…",
	synced: "Image files: Synchronized",
	error: "Image files: Sync needs attention",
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
	extraStatus={application.syncMode?.kind === "direct"
		? { status: application.directImageStatus, text: imageStatusText[application.directImageStatus] }
		: undefined}
	unifiedOrigin={env["PUBLIC_UNIFIED_ORIGIN"]}
	copy={loggerDeviceCopy}
	roomCode={application.syncMode?.phrase}
	saveSettings={application.saveSettings}
	allowSync={application.allowDirect}
	notify={(message, tone) => notifications.add(message, tone)}
	startNewChain={application.startNewChain}
/>
