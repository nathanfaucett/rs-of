<script lang="ts" module>
	import { type DeviceSyncStatus, deviceSettingsCopy } from "@ofsdk/ui";
</script>

<script lang="ts">
	import { DeviceSettings } from "@ofsdk/ui";
	import { resolve } from "$app/paths";
	import { env } from "$env/dynamic/public";
	import { application } from "$lib/auth/application.svelte";
	import { notifications } from "$lib/state/notifications.svelte";
	import { saveDeviceSettings } from "./sync-binding";

const imageStatusText: Record<DeviceSyncStatus, string> = {
	idle: "Image files: Local only",
	connecting: "Image files: Connecting…",
	syncing: "Image files: Synchronizing…",
	synced: "Image files: Synchronized",
	error: "Image files: Sync needs attention",
};
</script>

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
	copy={deviceSettingsCopy}
	saveSettings={saveDeviceSettings}
	allowSync={(roomId) => application.allowDirect(roomId)}
	notify={(message, tone) => notifications.add(message, tone)}
	startNewChain={() => application.startNewChain()}
/>
