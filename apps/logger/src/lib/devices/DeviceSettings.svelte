<script lang="ts" module>
	import type { DeviceSettingsCopy } from "@ofsdk/ui";
	import { defaultDeviceSettingsCopy } from "@ofsdk/ui";

	const deviceCopy: DeviceSettingsCopy = {
		...defaultDeviceSettingsCopy,
		intro:
			"Sync your own devices in one private Room. No account and no server sign-in are needed. Log records and image files start to exchange on their own when both devices are online in the same Room.",
		roomNewText:
			"Create a new Room for your devices, or join a Room with the 12-word code from one of your devices.",
		roomSwitchText:
			"This browser profile uses server sync. Choosing a Room moves this profile's data sync to that Room and stops server sync in this profile.",
		allowButton: "Allow direct Logger sync",
		allowText:
			"Allow direct Logger sync to exchange local Log records and image files with the other approved devices in this Room. This applies to all data in this browser profile, even while locked. You cannot change the bound Room.",
		directBound: "Direct Logger sync is bound to this Room.",
		codeText:
			"Enter these words on your other device, or scan its invitation. Keep the code private. It stays on your devices; only the Room ID reaches the signaling service.",
		listAutoText:
			"Approved devices exchange records and image files on their own. Records and images use their own connections. Open Logger on the other device; both must be online in the same Room.",
		syncStatus: {
			idle: "Ready to exchange records with your devices",
			connecting: "Connecting to your Room…",
			syncing: "Synchronizing Log records…",
			synced: "Direct Logger sync complete",
			error: "Direct Logger sync needs attention. Local Logs are still available.",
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
		? { status: application.directImageStatus, text: imageStatusText[application.directImageStatus] }
		: undefined}
	unifiedOrigin={env["PUBLIC_UNIFIED_ORIGIN"]}
	copy={deviceCopy}
	saveSettings={saveDeviceSettings}
	allowSync={(roomId) => application.allowDirect(roomId)}
/>
