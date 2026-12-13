<script lang="ts" module>
	import type { DeviceSettingsCopy } from "@ofsdk/ui";
	import { defaultDeviceSettingsCopy } from "@ofsdk/ui";

	const deviceCopy: DeviceSettingsCopy = {
		...defaultDeviceSettingsCopy,
		intro:
			"Direct sync does not need a server account. Use the same Logger web address and trusted signaling URL on both devices. Ask whoever runs your signaling service for its URL.",
		roomWarning: "This phrase protects your Logger Room only. It is not a password for your logs.",
		allowHeading: "Allow Logger sync",
		allowButton: "Allow direct Logger sync",
		allowText:
			"Allow sync on both devices. This allows approved devices to exchange local Logs and image files in this browser profile, even while locked. You cannot change the bound Room or switch to server sync in this profile.",
		directBound: "Direct Logger sync is bound to this Room.",
		syncButton: "Sync Logger",
		syncHint:
			"For direct sync, keep Logger open on the other device and select Sync Logger. Records and image files exchange on their own connections.",
		syncStatus: {
			idle: "Ready for a sync request",
			connecting: "Connecting to device…",
			syncing: "Synchronizing Logs and images…",
			synced: "Direct sync complete",
			error: "Direct sync did not complete. Try again. Local Logs are still available.",
		},
	};
</script>

<script lang="ts">
	import { DeviceSettings, type DeviceSyncStatus } from "@ofsdk/ui";
	import { resolve } from "$app/paths";
	import { env } from "$env/dynamic/public";
	import { application } from "$lib/auth/application.svelte";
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
		? { text: imageStatusText[application.directImageStatus] }
		: undefined}
	requesting={application.requestingDirectSync}
	unifiedOrigin={env["PUBLIC_UNIFIED_ORIGIN"]}
	copy={deviceCopy}
	saveSettings={saveDeviceSettings}
	allowSync={(roomId) => application.allowDirect(roomId)}
	syncNow={(publicKey) => application.syncDirect(publicKey)}
/>
