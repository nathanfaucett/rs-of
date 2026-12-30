<script lang="ts">
	import { Button, DeviceSettings } from "@ofsdk/ui";
	import { resolve } from "$app/paths";
	import { env } from "$env/dynamic/public";
	import { application } from "$lib/auth/application.svelte";
	import { notifications } from "$lib/state/notifications.svelte";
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
	serverSyncNotice={`${application.workspaceAccount ? `Workspace for ${application.workspaceAccount.label}` : "Default workspace"}: A Room syncs records and images and stops server sync for this profile. Local data stays here. To resume server sync, open Sync code and reset options, select Turn off device sync, then sign in if needed.`}
	directStatus={application.directStatus}
	directSession={application.directSession}
	unifiedOrigin={env["PUBLIC_UNIFIED_ORIGIN"]}
	roomCode={application.syncMode?.phrase}
	saveSettings={application.saveSettings}
	allowSync={application.allowDirect}
	notify={(message, tone) => notifications.add(message, tone)}
	startNewChain={application.startNewChain}
	resetSyncChain={application.resetSyncChain}
/>
