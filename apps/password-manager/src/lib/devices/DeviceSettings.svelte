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
	serverSyncNotice={application.isSignedIn ? "Linked and shared vaults can sync both directly and through the Sync Server." : undefined}
	directStatus={application.directStatus}
	directSession={application.directSession}
	unifiedOrigin={env["PUBLIC_UNIFIED_ORIGIN"]}
	saveSettings={saveDeviceSettings}
	allowSync={(roomId, _code, createdHere) => application.allowDirect(roomId, createdHere)}
	notify={(message, tone) => notifications.add(message, tone)}
	startNewChain={() => application.startNewChain()}
	resetSyncChain={() => application.resetSyncChain()}
/>
