<script lang="ts" module>
	import type { DeviceSettingsCopy } from "@ofsdk/ui";
	import { defaultDeviceSettingsCopy } from "@ofsdk/ui";

	const deviceCopy: DeviceSettingsCopy = {
		...defaultDeviceSettingsCopy,
		intro:
			"Direct sync does not need a server account. Use the same Password Manager web address and trusted signaling URL on both devices. Ask whoever runs your signaling service for its URL.",
		roomWarning: "This is not your vault master password.",
		allowHeading: "Allow vault sync",
		allowButton: "Allow direct vault sync",
		allowText:
			"Allow sync on both devices. This allows approved devices to exchange all encrypted vault history in this browser profile, even while locked. You cannot change the bound Room or switch to server sync in this profile.",
		directBound: "Direct vault sync is bound to this Room.",
		syncButton: "Sync vault",
		syncHint:
			"For direct sync, keep Password Manager open on the other device and select Sync vault. To restore to a clean profile, sync before creating a vault. Unlock the restored vault with its existing master password.",
		syncStatus: {
			idle: "Ready for a sync request",
			connecting: "Connecting to device…",
			syncing: "Synchronizing encrypted vault history…",
			synced: "Direct vault sync complete",
			error: "Direct vault sync did not complete. Try again. Local vaults are still available.",
		},
	};
</script>

<script lang="ts">
	import { DeviceSettings } from "@ofsdk/ui";
	import { resolve } from "$app/paths";
	import { env } from "$env/dynamic/public";
	import { application } from "$lib/auth/application.svelte";
	import { saveDeviceSettings } from "./vault-binding";
</script>

<DeviceSettings
	settingsPath={resolve("/settings")}
	mode={application.syncMode}
	authenticated={application.isAuthenticated}
	directStatus={application.directStatus}
	directSession={application.directSession}
	requesting={application.requestingDirectSync}
	unifiedOrigin={env["PUBLIC_UNIFIED_ORIGIN"]}
	copy={deviceCopy}
	saveSettings={saveDeviceSettings}
	allowSync={(roomId) => application.allowDirect(roomId)}
	syncNow={(publicKey) => application.syncDirect(publicKey)}
/>
