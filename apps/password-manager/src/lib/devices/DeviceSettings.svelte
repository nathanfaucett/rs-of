<script lang="ts" module>
	import type { DeviceSettingsCopy } from "@ofsdk/ui";
	import { defaultDeviceSettingsCopy } from "@ofsdk/ui";

	const deviceCopy: DeviceSettingsCopy = {
		...defaultDeviceSettingsCopy,
		intro:
			"Direct sync needs no account and no server sign-in. Two devices exchange encrypted vault history automatically when both are online in the same private Room. Use the same Password Manager web address and trusted signaling URL on both devices.",
		roomPrivate:
			"A Room is one 12-word phrase. Create it here and enter the same phrase on your other device. The phrase never leaves this device. Only the Room ID reaches the signaling service.",
		roomKept:
			"Keep this phrase. This device stores only the Room ID and cannot show the phrase again. You need the phrase to add another device.",
		roomWarning: "This phrase protects your Room. It is not your vault master password.",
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
