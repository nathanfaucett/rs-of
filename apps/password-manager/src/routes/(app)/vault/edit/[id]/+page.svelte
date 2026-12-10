<script lang="ts">
import { ArrowLeft } from "@lucide/svelte";
import { Button, PageHeader } from "@ofsdk/ui";;

import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import SecretEditor from "$lib/vault/secrets/components/SecretEditor.svelte";

let { data, params } = $props();
let vaultData = $derived(vaultStateModule.vaultData);
let recordId = $derived<string | null>(data?.id ?? params.id);

function returnToVault() {
    void goto(resolve("/vault"));
}
</script>

<svelte:head><title>Edit item | Password Manager</title></svelte:head>

<div class="flex min-h-0 grow overflow-auto px-3 pb-6 pt-16 sm:px-6 lg:pt-6">
    {#if vaultData}
        <div class="w-full max-w-3xl mx-auto">
            <PageHeader title="Edit item" description="Changes are encrypted and stored when you save.">
                {#snippet actions()}
                    <Button variant="ghost" size="md" type="button" onclick={returnToVault} aria-label="Back to vault">
                        <ArrowLeft class="w-4 h-4 mr-1" /> Back
                    </Button>
                {/snippet}
            </PageHeader>
            {#if recordId}
                {#key recordId}
                    <SecretEditor vault={vaultData.vault} recordId={recordId} onExit={returnToVault} />
                {/key}
            {:else}
                <div class="flex items-center justify-center h-64">
                    <p class="text-muted-foreground">Loading item...</p>
                </div>
            {/if}
        </div>
    {:else}
        <p class="text-center text-muted-foreground">Loading vault...</p>
    {/if}
</div>
