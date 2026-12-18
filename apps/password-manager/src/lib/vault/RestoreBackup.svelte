<script lang="ts">
import { Alert, Button, Card, FormField, Input, inputVariants } from "@ofsdk/ui";

import { onDestroy } from "svelte";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import { BACKUP_MAX_BYTES } from "./backup";
import type { VaultIdentity } from "./vault";

let { onrestored, oncancel }: { onrestored: (identity: VaultIdentity) => Promise<void>; oncancel: () => void } = $props();
let files = $state<FileList>();
let password = $state("");
let prepared = $state.raw<{ id: string; label: string; recordCount: number }>();
let collision = $state(false);
let busy = $state(false);
let error = $state("");
let active = true;
onDestroy(() => { active = false; prepared = undefined; password = ""; });

async function validate() {
    if (busy) return;
    error = "";
    const file = files?.[0];
    if (!file || !password) { error = "Select a backup file and enter its master password."; return; }
    if (file.size > BACKUP_MAX_BYTES) { error = "Backup exceeds the 16 MiB limit. Keep the original file."; return; }
    busy = true;
    try {
        // The vault session validates the backup and its password. The page reads no vault database.
        const result = await vaultStateModule.prepareRestore(password, await file.text());
        const exists = (await vaultStateModule.refreshVaults()).some((entry) => entry.id === result.id);
        if (!active) return;
        password = "";
        collision = exists;
        prepared = result;
    } catch (cause) {
        if (active) error = cause instanceof Error ? cause.message : "Cannot read the backup. Keep the original file and retry.";
    } finally {
        if (active) busy = false;
    }
}
function chooseAnotherBackup() {
    prepared = undefined;
    files = undefined;
    password = "";
    collision = false;
    error = "";
}

async function restore() {
    if (busy || !prepared || collision) return;
    error = "";
    busy = true;
    try {
        const identity = await vaultStateModule.confirmRestore();
        if (active) await onrestored(identity);
    } catch (cause) {
        if (active) error = cause instanceof Error ? cause.message : "Restore failed. Keep the backup and check the selector before retrying.";
    } finally {
        if (active) busy = false;
    }
}
</script>

<Card title="Restore encrypted backup" description="Restore a local vault from an encrypted file. This does not overwrite an existing vault.">
    <div class="flex flex-col gap-4">
        {#if error}<Alert tone="danger">{error}</Alert>{/if}
        {#if prepared}
            <h3 class="text-sm font-semibold">2. Restore the vault</h3>
            <p class="break-words" role="status">Validated encrypted backup. ID: {prepared.id}. {prepared.recordCount} encrypted records.</p>
            <p class="text-sm text-muted-foreground">After restore, unlock the vault and check your data before discarding the backup.</p>
            {#if collision}
                <Alert tone="danger">This vault ID already exists. Select the existing vault, or restore in a clean browser profile. Do not delete the source vault.</Alert>
            {/if}
            <div class="flex flex-wrap gap-2">
                {#if !collision}<Button variant="primary" size="md" type="button" disabled={busy} onclick={restore}>{busy ? "Restoring…" : "Restore vault"}</Button>{/if}
                <Button variant="secondary" size="md" type="button" disabled={busy} onclick={chooseAnotherBackup}>Choose another backup</Button>
            </div>
        {:else}
            <form class="grid gap-4" onsubmit={(event) => { event.preventDefault(); void validate(); }}>
                <h3 class="text-sm font-semibold">1. Validate the backup</h3>
                <FormField id="backup-file" label="Encrypted backup file" required>
                    {#snippet children(control)}
                        <input {...control} type="file" accept=".json,application/json" bind:files disabled={busy} class={inputVariants()} />
                    {/snippet}
                </FormField>
                <FormField id="backup-password" label="Backup master password" description="Use the vault master password from when the backup was made, not your server account password." required>
                    {#snippet children(control)}
                        <Input {...control} type="password" autocomplete="off" bind:value={password} disabled={busy} />
                    {/snippet}
                </FormField>
                <div><Button variant="primary" size="md" type="submit" disabled={busy}>{busy ? "Validating…" : "Validate backup"}</Button></div>
            </form>
        {/if}
        <Button variant="secondary" size="md" type="button" disabled={busy} onclick={oncancel}>Back to vault selector</Button>
    </div>
</Card>
