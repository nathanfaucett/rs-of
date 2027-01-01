<script lang="ts">
	import { Alert, Card } from "@ofsdk/ui";
	import { application } from "$lib/auth/application.svelte";
	import SharedVaultInvite from "./SharedVaultInvite.svelte";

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
			<ul class="grid gap-2">
				{#each application.invites as invite (invite.resourceId)}
					<SharedVaultInvite {invite} showId={sharesOwner(invite.ownerSubject)} />
				{/each}
			</ul>
		</div>
	</Card>
{/if}
