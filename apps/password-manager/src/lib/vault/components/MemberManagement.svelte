<script lang="ts">
	import type { ResourceMemberRole } from "@ofsdk/sdk";
	import { Alert, Button, Card, ConfirmDialog, FormField, focusFirstInvalid, Input } from "@ofsdk/ui";
	import { onMount, untrack } from "svelte";
	import { application } from "$lib/auth/application.svelte";
	import type { MemberView } from "$lib/auth/members";
	import { errorMessage } from "$lib/shared/messages";

	let subject = $state("");
	let inviteError = $state("");
	let busy = $state(false);
	let revoking = $state<{ member: MemberView; row: HTMLElement | null }>();
	let confirmRevoke = $state(false);
	/** A successful revoke removes the Revoke button, so focus goes to the member row. */
	let focusRow = false;
	const id = $props.id();

	const roles: { value: ResourceMemberRole; label: string }[] = [
		{ value: "read-only", label: "Read only" },
		{ value: "read-write", label: "Read and write" },
	];
	const stateLabels: Record<MemberView["state"], string> = {
		pending: "Invite sent",
		keyed: "Invite accepted",
		ready: "Access given",
		claimed: "Joined",
		revoked: "Revoked",
	};

	// The vault key lives only while the vault is unlocked, so this view refreshes on mount.
	onMount(() => {
		untrack(() => void application.refreshMembers());
	});

	async function invite(form: HTMLFormElement) {
		if (busy) return;
		busy = true;
		inviteError = "";
		try {
			await application.inviteMember(subject);
			subject = "";
		} catch (cause) {
			inviteError = errorMessage(cause, "Could not send the invite. Try again.");
			void focusFirstInvalid(form);
		} finally {
			busy = false;
		}
	}

	async function revoke() {
		if (busy || !revoking) return;
		const { member } = revoking;
		busy = true;
		focusRow = true;
		confirmRevoke = false;
		try {
			await application.revokeMember(member.subject);
		} finally {
			busy = false;
		}
	}
</script>

<Card
	title="Vault members"
	description="Members can read and edit this vault. An invite contains no secret."
>
	<div class="grid gap-3">
		{#if application.memberError}<Alert tone="danger">{application.memberError}</Alert>{/if}
		<!-- A disabled button loses keyboard focus, so the buttons stay enabled while they work. -->
		<form
			class="grid gap-3"
			onsubmit={(event) => {
				event.preventDefault();
				void invite(event.currentTarget);
			}}
		>
			<FormField
				label="Person's sharing ID"
				description="Ask the person to sign in, open Settings → Sharing, and send you their sharing ID."
				required
				issues={inviteError ? [{ message: inviteError }] : []}
			>
				{#snippet children(control)}
					<Input
						{...control}
						bind:value={subject}
						oninput={() => { inviteError = ""; }}
						readOnly={busy}
						autocomplete="off"
						spellcheck={false}
					/>
				{/snippet}
			</FormField>
			<div>
				<Button variant="default" size="md" type="submit" aria-busy={busy}>
					{busy ? "Working…" : "Invite member"}
				</Button>
			</div>
		</form>
		{#if application.members.length === 0}
			<p class="text-sm text-muted-foreground">No member has access to this vault yet.</p>
		{:else}
			<ul class="grid gap-2">
				{#each application.members as member, index (member.subject)}
					<li tabindex="-1" class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border px-3 py-2">
						<div id={`${id}-member-${index}`} class="min-w-0">
							<p class="break-all text-sm font-medium">{member.subject}</p>
							<p class="text-sm text-muted-foreground">
								{roles.find((entry) => entry.value === member.role)?.label ?? member.role} ·
								{stateLabels[member.state]}
							</p>
						</div>
						{#if member.state !== "revoked"}
							<Button
								variant="secondary"
								size="md"
								type="button"
								aria-describedby={`${id}-member-${index}`}
								onclick={(event) => {
									if (busy) return;
									revoking = { member, row: event.currentTarget.closest("li") };
									focusRow = false;
									confirmRevoke = true;
								}}
							>
								Revoke
							</Button>
						{/if}
					</li>
				{/each}
			</ul>
		{/if}
	</div>
</Card>

<ConfirmDialog
	bind:open={confirmRevoke}
	title="Revoke access?"
	description="This person can no longer sync this vault with your server. They keep the copy they already have."
	confirmLabel="Revoke access"
	onconfirm={() => void revoke()}
	finalFocus={() => (focusRow ? revoking?.row : undefined)}
>
	{#snippet details()}
		<p class="mb-3 break-all text-sm">Sharing ID: {revoking?.member.subject}</p>
	{/snippet}
</ConfirmDialog>
