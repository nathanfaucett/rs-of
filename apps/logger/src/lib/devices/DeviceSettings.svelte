<script lang="ts">
	import { DeviceSettings } from "@ofsdk/ui";
	import { resolve } from "$app/paths";
	import { application } from "$lib/auth/application.svelte";
	import { notifications } from "$lib/state/notifications.svelte";
</script>

<DeviceSettings
	sync={application.deviceSync}
	settingsPath={resolve("/settings")}
	serverSyncNotice={`${application.workspaceAccount ? `Workspace for ${application.workspaceAccount.label}` : "Default workspace"}: A Room syncs records and images and stops server sync for this profile. Local data stays here. To resume server sync, open Sync code and reset options, select Turn off device sync, then sign in if needed.`}
	notify={(message, tone) => notifications.add(message, tone)}
/>
