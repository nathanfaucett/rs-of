<script lang="ts">
import { Lock } from "@lucide/svelte";
import { Alert, Button, buttonVariants, Card, PageHeader } from "@ofsdk/ui";

import { resolve } from "$app/paths";
import { application } from "$lib/auth/application.svelte";
import DeviceSettings from "$lib/devices/DeviceSettings.svelte";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import MemberManagement from "$lib/vault/components/MemberManagement.svelte";
import SyncStatus from "$lib/vault/components/SyncStatus.svelte";
import LockSettingsControl from "$lib/vault/LockSettings.svelte";

let error = $state("");
let notice = $state("");
let busy = $state(false);
let signingOut = $state(false);

async function signOut() {
	signingOut = true;
	try { await application.signout(); } finally { signingOut = false; }
}
let session = 0;

let vaultData = $derived(vaultStateModule.vaultData);

async function downloadBackup() {
	if (!vaultData || busy) return;
	busy = true;
	error = "";
	notice = "";
	const vault = vaultData.vault;
	const request = session;
	try {
		const backup = await vault.exportBackup();
		if (vaultData.inactivity.check() || request !== session) return;
		const url = URL.createObjectURL(new Blob([backup], { type: "application/json" }));
		const link = document.createElement("a");
		link.href = url;
		link.download = `vault-${vault.id}-encrypted-backup.json`;
		document.body.append(link);
		try { link.click(); } finally {
			link.remove();
			setTimeout(() => URL.revokeObjectURL(url), 1000);
		}
		notice = "Download requested. Check that the file was saved.";
	} catch (cause) {
		if (request === session) error = cause instanceof Error ? cause.message : "Backup download failed.";
	} finally {
		if (request === session) busy = false;
	}
}
</script>

<svelte:head><title>Settings | Password Manager</title></svelte:head>

<div class="min-w-0">
	<div class="grid w-full min-w-0  gap-6">
		<PageHeader title="Settings" description="Manage vault protection, backups, and direct device sync." />
		{#if vaultData}
			<Card title="Automatic lock">
				<LockSettingsControl settings={vaultData.lockSettings} onsave={vaultStateModule.saveLockSettings} />
			</Card>

			<Card title="Encrypted backup" description="Keep an encrypted copy outside this browser. Browser storage is not a backup.">
				<div class="grid gap-3">
					{#if error}<Alert tone="danger">{error}</Alert>{/if}
					{#if notice}<Alert tone="success">{notice}</Alert>{/if}
					<p class="text-sm text-muted-foreground">To verify recovery, open the vault selector in a clean browser profile and choose Restore encrypted backup. Use the vault master password from when you made the backup.</p>
					<div><Button variant="secondary" size="md" type="button" disabled={busy} onclick={() => void downloadBackup()}>{busy ? "Preparing backup…" : "Download encrypted backup"}</Button></div>
				</div>
			</Card>

			<MemberManagement />

			<Card title="Session" description="Lock the vault now. You will need your master password to unlock it again.">
				<Button variant="danger" size="md" class="flex items-center gap-2" type="button" onclick={() => void vaultStateModule.lockVault()}>
					<Lock class="h-4 w-4" aria-hidden="true" />
					Lock vault
				</Button>
			</Card>
		{:else}
			<div><a class={buttonVariants({ variant: "secondary", size: "md" })} href={resolve("/")}>Back to vault selector</a></div>
		{/if}
		{#if application.syncMode?.kind !== "direct" || application.isAuthenticated || application.logoutError}
			<Card title="Sync Server" description="Optional. Sign in to sync encrypted vault data with your server. Your master password stays local.">
				<SyncStatus />
				{#if application.logoutError}<Alert tone="danger">{application.logoutError}</Alert>{/if}
				{#if application.isAuthenticated || application.logoutError}
					<Button variant="secondary" disabled={signingOut} onclick={signOut}>{signingOut ? "Signing out…" : application.logoutError ? "Retry sign-out" : "Sign out"}</Button>
				{:else}
					<a class={buttonVariants({ variant: "secondary" })} href={resolve("/login")}>Sign in to sync</a>
				{/if}
			</Card>
		{/if}
		<Card><DeviceSettings /></Card>
	</div>
</div>
