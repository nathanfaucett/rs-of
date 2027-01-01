<script lang="ts">
	import { Alert, Button } from "@ofsdk/ui";
	import { application } from "$lib/auth/application.svelte";
	import type { InviteView } from "$lib/auth/invites";
	import { roleLabels } from "$lib/auth/members";
	import { errorMessage } from "$lib/shared/messages";

	let { invite, showId, canAccept }: {
		invite: InviteView;
		showId: boolean;
		/** An invite needs the keys of an open account vault. */
		canAccept: boolean;
	} = $props();

	const id = $props.id();
	let busy = $state(false);
	let error = $state("");

	const steps: Record<InviteView["state"], { text: string; action: string }> = {
		pending: { text: "Accept this invite to ask the owner for access.", action: "Accept" },
		keyed: {
			text: "Accepted. Wait until the owner opens this vault while signed in. You can leave this page and open the vault here later.",
			action: "Check again",
		},
		ready: { text: "The owner gave you access. You can open the vault now.", action: "Open vault" },
		claimed: { text: "You joined this vault.", action: "Open vault" },
	};
	const step = $derived(steps[invite.state]);

	async function accept() {
		if (busy) return;
		busy = true;
		error = "";
		try {
			await application.acceptInvite(invite.resourceId);
		} catch (cause) {
			error = errorMessage(cause, "Could not accept this invite. Try again.");
		} finally {
			busy = false;
		}
	}
</script>

<li class="grid gap-2 rounded-lg border border-border px-3 py-2">
	<div class="flex flex-wrap items-center justify-between gap-2">
		<div class="min-w-0 flex-1 basis-60">
			<div id={`${id}-invite`}>
				<p class="break-all text-sm font-medium">Owner's sharing ID: {invite.ownerSubject}</p>
				<p class="text-sm text-muted-foreground">Access: {roleLabels[invite.role]}</p>
				{#if showId}
					<p class="break-all text-xs text-muted-foreground">Invite ID: {invite.resourceId}</p>
				{/if}
			</div>
			{#if canAccept}<p role="status" class="text-sm text-muted-foreground">{step.text}</p>{/if}
		</div>
		<!-- A disabled button loses keyboard focus, so this one stays enabled while it works. -->
		{#if canAccept}<Button
			variant={invite.state === "keyed" ? "secondary" : "default"}
			type="button"
			aria-busy={busy}
			aria-describedby={`${id}-invite`}
			onclick={() => void accept()}
		>
			{busy ? "Working…" : step.action}
		</Button>{/if}
	</div>
	{#if error}<Alert tone="danger">{error}</Alert>{/if}
</li>
