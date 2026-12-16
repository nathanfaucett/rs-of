<script lang="ts" module>
	import { deviceSettingsCopy } from "@ofsdk/ui";

	const copy = {
		...deviceSettingsCopy,
		roomSwitchText: "The active vault will sync in this Room instead of with the Sync Server. Other vaults keep server sync.",
		newChainText: "Starting a new sync chain leaves this Room and its approved devices. The bound vault moves to the new Room.",
		allowText: "Allow the active vault to sync with approved devices in this Room. If no vault is open, this applies to the primary vault. To change Rooms, start a new sync chain.",
	};
</script>

<script lang="ts">
	import { DeviceSettings } from "@ofsdk/ui";
	import { resolve } from "$app/paths";
	import { env } from "$env/dynamic/public";
	import { application } from "$lib/auth/application.svelte";
	import { notifications } from "$lib/shared/state/notifications.svelte";
	import { saveDeviceSettings } from "./vault-binding";
</script>

<DeviceSettings
	settingsPath={resolve("/settings")}
	mode={application.syncMode}
	authenticated={application.isAuthenticated}
	directStatus={application.directStatus}
	directSession={application.directSession}
	unifiedOrigin={env["PUBLIC_UNIFIED_ORIGIN"]}
	{copy}
	saveSettings={saveDeviceSettings}
	allowSync={(roomId, _code, createdHere) => application.allowDirect(roomId, createdHere)}
	notify={(message, tone) => notifications.add(message, tone)}
	startNewChain={() => application.startNewChain()}
/>
