<script lang="ts" module>
	import type { DeviceSettingsCopy } from "@ofsdk/ui";
	import { defaultDeviceSettingsCopy } from "@ofsdk/ui";

	const deviceCopy: DeviceSettingsCopy = {
		...defaultDeviceSettingsCopy,
		intro:
			"Sync your own devices with one private sync code. No account and no server sign-in are needed. Encrypted vault history starts to exchange on its own when both devices are online in the same Room.",
		setupText:
			"Device sync uses one private 12-word code. Create it here, then give it to your other device. The code never leaves this device. Only the Room ID reaches the signaling service.",
		allowHeading: "Direct vault sync on this device",
		allowButton: "Allow direct vault sync",
		allowText:
			"Allow direct vault sync to exchange encrypted vault history with the other approved devices in this Room. This applies to all vaults in this browser profile, even while locked. You cannot change the bound Room or switch to server sync in this profile.",
		directBound: "Direct vault sync is bound to this Room.",
		syncStatus: {
			idle: "Ready to exchange with your devices",
			connecting: "Connecting to your Room…",
			syncing: "Synchronizing encrypted vault history…",
			synced: "Direct vault sync complete",
			error: "Direct vault sync needs attention. Local vaults are still available.",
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
	unifiedOrigin={env["PUBLIC_UNIFIED_ORIGIN"]}
	copy={deviceCopy}
	saveSettings={saveDeviceSettings}
	allowSync={(roomId) => application.allowDirect(roomId)}
/>
