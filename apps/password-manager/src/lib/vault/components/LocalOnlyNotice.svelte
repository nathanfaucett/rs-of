<script lang="ts">
	import { Alert, Button } from "@ofsdk/ui";
	import { onMount } from "svelte";
	import { resolve } from "$app/paths";
	import { application } from "$lib/auth/application.svelte";
	import { dismissLocalOnlyNotice, localOnlyNoticeDismissed } from "$lib/vault/local-only-notice";

	let { vaultId, ondismiss }: { vaultId: string; ondismiss: () => void } = $props();

	let dismissed = $state(true);
	let error = $state("");
	const linkClass = "font-medium text-primary underline underline-offset-4";

	onMount(async () => {
		// If the saved choice cannot be read, show the notice.
		dismissed = await localOnlyNoticeDismissed(vaultId).catch(() => false);
	});

	async function dismiss() {
		error = "";
		try {
			await dismissLocalOnlyNotice(vaultId);
		} catch {
			error = "Could not save this choice. Try again.";
			return;
		}
		dismissed = true;
		ondismiss();
	}
</script>

{#if application.localOnly && !dismissed}
	<div class="mb-3">
		<Alert tone="warning" title="This vault is only on this device">
			<p>If you lose this device or delete the app data, you can lose your items. Export the vault or set up sync.</p>
			<div class="mt-2 flex flex-wrap items-center gap-x-4 gap-y-2">
				<a class={linkClass} href={resolve("/tools/export")}>Export this vault</a>
				<a class={linkClass} href={resolve("/settings")}>Add a device</a>
				<a class={linkClass} href={resolve("/settings")}>Connect a server</a>
				<Button variant="secondary" size="sm" type="button" onclick={dismiss}>Dismiss</Button>
			</div>
			{#if error}<p class="mt-2">{error}</p>{/if}
		</Alert>
	</div>
{/if}
