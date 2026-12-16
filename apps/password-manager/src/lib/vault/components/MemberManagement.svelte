<script lang="ts">
	import type { ResourceMemberRole } from "@ofsdk/sdk";
	import { Alert, Button, Card, FormField, Input, Select } from "@ofsdk/ui";
	import { onMount, untrack } from "svelte";
	import { application } from "$lib/auth/application.svelte";
	import type { MemberView } from "$lib/auth/members";

	let subject = $state("");
	let role = $state<ResourceMemberRole>("read-write");
	let busy = $state(false);

	const roles: { value: ResourceMemberRole; label: string }[] = [
		{ value: "read-only", label: "Read only" },
		{ value: "read-write", label: "Read and write" },
	];
	const stateLabels: Record<MemberView["state"], string> = {
		pending: "Invite sent",
		keyed: "Public key received",
		ready: "Vault key shared",
		claimed: "Joined",
		revoked: "Revoked",
	};

	// The vault key lives only while the vault is unlocked, so this view refreshes on mount.
	onMount(() => {
		untrack(() => void application.refreshMembers());
	});

	async function invite() {
		if (busy) return;
		busy = true;
		try {
			await application.inviteMember(subject, role);
			subject = "";
		} finally {
			busy = false;
		}
	}

	async function revoke(member: MemberView) {
		if (busy || member.state === "revoked") return;
		busy = true;
		try {
			await application.revokeMember(member.subject);
		} finally {
			busy = false;
		}
	}
</script>

<Card
	title="Vault members"
	description="Invite a User by their sign-in subject. The invite contains no secret. The server stores the vault key only in encrypted form."
>
	<div class="grid gap-3">
		{#if application.memberError}<Alert tone="danger">{application.memberError}</Alert>{/if}
		{#if !application.isAuthenticated}
			<p class="text-sm text-muted-foreground">Sign in to sync this vault before you invite a member.</p>
		{:else}
			<form
				class="grid gap-3 sm:grid-cols-[minmax(0,1fr)_auto_auto] sm:items-end"
				onsubmit={(event) => {
					event.preventDefault();
					void invite();
				}}
			>
				<FormField label="Member User subject" required>
					{#snippet children(control)}
						<Input
							{...control}
							bind:value={subject}
							autocomplete="off"
							spellcheck={false}
							placeholder="User subject ID"
							disabled={busy}
						/>
					{/snippet}
				</FormField>
				<FormField label="Role">
					{#snippet children(control)}
						<Select {...control} bind:value={role} disabled={busy}>
							{#each roles as entry (entry.value)}
								<option value={entry.value}>{entry.label}</option>
							{/each}
						</Select>
					{/snippet}
				</FormField>
				<Button variant="primary" size="md" type="submit" disabled={busy || !subject.trim()}>
					{busy ? "Working…" : "Invite member"}
				</Button>
			</form>
			{#if application.members.length === 0}
				<p class="text-sm text-muted-foreground">No member has access to this vault yet.</p>
			{:else}
				<ul class="grid gap-2">
					{#each application.members as member (member.subject)}
						<li class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border px-3 py-2">
							<div class="min-w-0">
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
									disabled={busy}
									onclick={() => void revoke(member)}
								>
									Revoke
								</Button>
							{/if}
						</li>
					{/each}
				</ul>
			{/if}
			<p class="text-sm text-muted-foreground">
				A revoked member keeps the local copy on their own device, and the server refuses their later
				synchronization.
			</p>
		{/if}
	</div>
</Card>
