<script lang="ts">
import { Lock } from "@lucide/svelte";
import { Alert, Button, Card } from "@ofsdk/ui";

import DeviceSettings from "$lib/devices/DeviceSettings.svelte";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import LockSettingsControl from "$lib/vault/LockSettings.svelte";

let error = $state("");
let notice = $state("");
let busy = $state(false);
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

<div class="flex min-h-0 grow items-start justify-center overflow-auto p-4 sm:p-6">
	<div class="w-full min-w-0 max-w-3xl">
		<Card title="Settings" description="Manage this device and your vault settings.">
			<div class="flex flex-col gap-6">
				{#if error}<Alert tone="danger">{error}</Alert>{/if}
				{#if notice}<Alert tone="success">{notice}</Alert>{/if}

				<DeviceSettings />
				{#if vaultData}
					<section class="flex flex-col gap-4 border-t border-border pt-6">
						<h2 class="text-sm font-semibold">Automatic lock</h2>
						<LockSettingsControl settings={vaultData.lockSettings} onsave={vaultStateModule.saveLockSettings} />
					</section>

					<section class="flex flex-col gap-2 border-t border-border pt-6">
						<h2 class="text-sm font-semibold">Encrypted backup</h2>
						<p class="text-sm text-muted-foreground">Download an encrypted copy of this vault. Opening it requires your master password.</p>
						<div>
							<Button variant="secondary" size="md" type="button" disabled={busy} onclick={() => void downloadBackup()}>{busy ? "Preparing backup…" : "Download encrypted backup"}</Button>
						</div>
					</section>

					<section class="flex flex-col gap-2 border-t border-border pt-6">
						<h2 class="text-sm font-semibold">Session</h2>
						<p class="text-sm text-muted-foreground">Lock the vault now. You will need your master password to unlock it again.</p>
						<div>
							<Button variant="danger" size="md" class="flex items-center gap-2" type="button" onclick={() => void vaultStateModule.lockVault()}>
								<Lock class="h-4 w-4" />
								Lock vault
							</Button>
						</div>
					</section>
				{/if}
			</div>
		</Card>
	</div>
</div>
