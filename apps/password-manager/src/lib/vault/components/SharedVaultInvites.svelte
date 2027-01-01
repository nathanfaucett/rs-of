<script lang="ts">
	import { Alert, Card } from "@ofsdk/ui";
	import { onMount } from "svelte";
	import { application } from "$lib/auth/application.svelte";
	import { inviteNextStep } from "$lib/auth/invites";
	import { vaultStateModule } from "$lib/shared/state/vault.svelte";
	import type { VaultIdentity } from "$lib/vault/vault";
	import SharedVaultInvite from "./SharedVaultInvite.svelte";

	let { vaults }: { vaults: readonly VaultIdentity[] } = $props();

	const open = $derived(vaultStateModule.vaultData);
	const canAccept = $derived(!!open && vaultStateModule.isAccountVault(open));
	const nextStep = $derived(
		canAccept ? undefined : inviteNextStep(application.invites, vaults.some(vaultStateModule.isAccountVault))
	);

	onMount(() => void application.refreshInvites());

	function sharesOwner(ownerSubject: string) {
		return application.invites.filter((invite) => invite.ownerSubject === ownerSubject).length > 1;
	}
</script>

{#if application.invites.length > 0}
	<Card
		title="Shared vaults"
		description="Check the owner's sharing ID before you accept an invite. The vault name appears after the vault opens."
	>
		<div class="grid gap-3">
			{#if application.inviteError}<Alert tone="danger">{application.inviteError}</Alert>{/if}
			{#if nextStep}<Alert tone="info">{nextStep}</Alert>{/if}
			<ul class="grid gap-2">
				{#each application.invites as invite (invite.resourceId)}
					<SharedVaultInvite {invite} showId={sharesOwner(invite.ownerSubject)} {canAccept} />
				{/each}
			</ul>
		</div>
	</Card>
{/if}
