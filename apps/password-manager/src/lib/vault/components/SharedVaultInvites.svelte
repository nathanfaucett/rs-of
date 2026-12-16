<script lang="ts">
	import type { ResourceMemberRole } from "@ofsdk/sdk";
	import { Alert, Button, Card, FormField, inputVariants } from "@ofsdk/ui";
	import { application } from "$lib/auth/application.svelte";
	import type { InviteView } from "$lib/auth/invites";

	let password = $state("");
	let busy = $state(false);

	const roles: { value: ResourceMemberRole; label: string }[] = [
		{ value: "read-only", label: "Read only" },
		{ value: "read-write", label: "Read and write" },
	];
	const stateLabels: Record<InviteView["state"], string> = {
		pending: "Waiting for the owner to share the vault key",
		keyed: "Waiting for the owner to share the vault key",
		ready: "Ready to open with your password",
		claimed: "Joined",
	};

	async function accept() {
		if (busy || !password) return;
		busy = true;
		try {
			await application.acceptInvites(password);
			password = "";
		} finally {
			busy = false;
		}
	}
</script>

{#if application.invites.length > 0}
	<Card
		title="Shared vaults"
		description="Another User shared a vault with you. Accept it with your own password. The owner's password is never used. The server stores the vault key only in encrypted form."
	>
		<div class="grid gap-3">
			{#if application.inviteError}<Alert tone="danger">{application.inviteError}</Alert>{/if}
			<ul class="grid gap-2">
				{#each application.invites as invite (invite.resourceId)}
					<li class="rounded-lg border border-border px-3 py-2">
						<p class="text-sm font-medium">A vault another User shared with you</p>
						<p class="text-sm text-muted-foreground">
							{roles.find((entry) => entry.value === invite.role)?.label ?? invite.role} ·
							{stateLabels[invite.state]}
						</p>
						<p class="break-all text-xs text-muted-foreground">Resource: {invite.resourceId}</p>
					</li>
				{/each}
			</ul>
			{#if application.invites.some((invite) => invite.state !== "claimed")}
				<form
					class="grid gap-3 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-end"
					onsubmit={(event) => {
						event.preventDefault();
						void accept();
					}}
				>
					<FormField label="Your master password" required>
						{#snippet children(control)}
							<input
								{...control}
								class={inputVariants()}
								bind:value={password}
								type="password"
								autocomplete="current-password"
								disabled={busy}
							/>
						{/snippet}
					</FormField>
					<Button variant="primary" size="md" type="submit" disabled={busy || !password}>
						{busy ? "Working…" : "Accept vault"}
					</Button>
				</form>
				<p class="text-sm text-muted-foreground">
					This password also unlocks every other vault you own on this device.
				</p>
			{/if}
		</div>
	</Card>
{/if}
