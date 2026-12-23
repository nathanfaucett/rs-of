<script lang="ts">
import { Lock } from "@lucide/svelte";
import { checkNodeHealth } from "@ofsdk/sdk";
import { Alert, Button, buttonVariants, Card, PageHeader } from "@ofsdk/ui";

import { resolve } from "$app/paths";
import { application } from "$lib/auth/application.svelte";
import { normalizeNodeOrigin } from "$lib/auth/node-origin";
import DeviceSettings from "$lib/devices/DeviceSettings.svelte";
import { isExtension } from "$lib/shared/runtime";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import MemberManagement from "$lib/vault/components/MemberManagement.svelte";
import SyncStatus from "$lib/vault/components/SyncStatus.svelte";

import LockSettingsControl from "$lib/vault/LockSettings.svelte";

let error = $state("");
let notice = $state("");
let busy = $state(false);
let signingOut = $state(false);
let signingIn = $state(false);
let nodeOrigin = $state(application.nodeOrigin);
let nodeOverridden = $state(application.nodeOriginOverridden);
let nodeError = $state<string | null>(null);
let nodeSaved = $state(false);
let nodeSaving = $state(false);
let serverSettingsOpen = $state(isExtension && !application.isSignedIn);

function saveNodeOrigin(event: SubmitEvent) {
	event.preventDefault();
	if (nodeSaving) return;
	nodeSaving = true;
	nodeError = null;
	nodeSaved = false;
	void (async () => {
		try {
			const normalized = normalizeNodeOrigin(nodeOrigin);
			await checkNodeHealth(normalized);
			application.setNodeOrigin(normalized);
			nodeOrigin = application.nodeOrigin;
			nodeOverridden = application.nodeOriginOverridden;
			nodeSaved = true;
		} catch (cause) {
			nodeError = cause instanceof Error ? cause.message : "Could not save the Node URL.";
		} finally {
			nodeSaving = false;
		}
	})();
}

function resetNodeOrigin() {
	if (nodeSaving) return;
	nodeSaving = true;
	nodeError = null;
	nodeSaved = false;
	try {
		application.resetNodeOrigin();
		nodeOrigin = application.nodeOrigin;
		nodeOverridden = false;
	} catch (cause) {
		nodeError = cause instanceof Error ? cause.message : "Could not reset the Node URL.";
	} finally {
		nodeSaving = false;
	}
}

async function signOut() {
	signingOut = true;
	try { await application.signout(); } finally { signingOut = false; }
}

async function signIn() {
	signingIn = true;
	try { await application.signin(); } finally { signingIn = false; }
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

			<Card title={isExtension ? "Vault options" : "Export"} description="Transfer items with Bitwarden JSON or CSV.">
				<div class="flex flex-wrap gap-2">
					{#if isExtension}
						<a class={buttonVariants({ variant: "secondary" })} href={resolve("/vault/import")}>Import items</a>
					{/if}
					<a class={buttonVariants({ variant: "secondary" })} href={resolve("/settings/export")}>Export vault</a>
				</div>
			</Card>

			<MemberManagement />

			<Card title="Session" description="Lock the vault now. You will need your master password to unlock it again.">
				<Button variant="danger" size="md" class="w-fit items-center gap-2" type="button" onclick={() => void vaultStateModule.lockVault()}>
					<Lock class="h-4 w-4" aria-hidden="true" />
					Lock vault
				</Button>
			</Card>
		{:else}
			<div><a class={buttonVariants({ variant: "secondary", size: "md" })} href={resolve("/")}>Back to vault selector</a></div>
		{/if}
		<Card><DeviceSettings /></Card>
		<Card title="Sync Server" description="Optional. Sign in to sync encrypted vault data with your server. Your master password stays local.">
			<div class="grid gap-3">
				<SyncStatus />
				<details bind:open={serverSettingsOpen}>
				<summary class="cursor-pointer text-sm font-medium">Advanced server settings</summary>
				<form class="mt-2 grid gap-1 text-sm" onsubmit={saveNodeOrigin}>
					<label class="font-medium" for="node-origin">{isExtension ? "Sync Server URL" : "Node URL"}</label>
					<input
						id="node-origin"
						class="w-full rounded-md border border-border bg-background p-2 font-mono"
						inputmode="url"
						name="node-origin"
						autocomplete="off"
						spellcheck="false"
						placeholder="https://unified.localhost:1355"
						bind:value={nodeOrigin}
						disabled={application.isSignedIn || nodeSaving}
						oninput={() => { nodeSaved = false; nodeError = null; }}
						required
					/>
					<p class="text-xs text-muted-foreground">
						{application.isSignedIn
							? "Sign out to change the Node this browser signs in to."
							: "The Node this browser signs in to. Use it to point at another Node when sign-in is unavailable."}
					</p>
					{#if nodeError}<p class="text-xs text-destructive">{nodeError}</p>{/if}
					{#if nodeSaved}<p class="text-xs text-muted-foreground">Node URL saved. Sign in to use it.</p>{/if}
					<div class="flex flex-wrap gap-2 pt-1">
						<Button variant="secondary" size="sm" type="submit" disabled={application.isSignedIn || nodeSaving}>
							{nodeSaving ? "Checking…" : "Save Node URL"}
						</Button>
						{#if nodeOverridden}
							<Button variant="ghost" size="sm" type="button" disabled={application.isSignedIn || nodeSaving} onclick={resetNodeOrigin}>
								Reset to default
							</Button>
						{/if}
					</div>
				</form>
				</details>
				{#if isExtension && application.error}<Alert tone="danger">{application.error}</Alert>{/if}
				{#if isExtension && application.isSignedIn}
					<p role="status">Storage sync: {application.syncStatus}</p>
				{/if}
				{#if isExtension}
					{#each Object.entries(application.syncErrors) as [database, failure] (database)}
						<Alert tone="danger">{failure}</Alert>
					{/each}
				{/if}
				{#if application.logoutError}<Alert tone="danger">{application.logoutError}</Alert>{/if}
				{#if application.isSignedIn || application.logoutError}
					<Button variant="secondary" class="justify-self-start" disabled={signingOut} onclick={signOut}>{signingOut ? "Signing out…" : application.logoutError ? "Retry sign-out" : "Sign out"}</Button>
				{:else}
					<Button variant="secondary" class="justify-self-start" disabled={signingIn} onclick={signIn}>{signingIn ? "Redirecting…" : "Sign in to sync"}</Button>
				{/if}
			</div>
		</Card>
	</div>
</div>
