<script lang="ts">
import { ArrowLeft } from "@lucide/svelte";
import { Button, PageHeader } from "@ofsdk/ui";;

import { resolve } from "$app/paths";
import { leavePage } from "$lib/shared/state/leave-page";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import SecretEditor from "$lib/vault/secrets/components/SecretEditor.svelte";
import { itemPage, reportMissingItem } from "$lib/vault/secrets/item-page";

let { params } = $props();
let vaultData = $derived(vaultStateModule.vaultData);

function returnToVault() {
    leavePage(resolve("/vault"), itemPage(params.id));
}

function reportMissing() {
    reportMissingItem();
    leavePage(resolve("/vault"));
}
</script>

<svelte:head><title>Edit item | Password Manager</title></svelte:head>

<div class="min-w-0">
    {#if vaultData}
        <div class="w-full  mx-auto">
            <PageHeader title="Edit item" description="Changes are encrypted and stored when you save.">
                {#snippet actions()}
                    <Button variant="ghost" size="md" type="button" onclick={returnToVault} aria-label="Back to vault">
                        <ArrowLeft class="w-4 h-4 mr-1" /> Back
                    </Button>
                {/snippet}
            </PageHeader>
            {#key params.id}
                <SecretEditor vault={vaultData.vault} recordId={params.id} onSaved={(id) => leavePage(itemPage(id))} onCancel={returnToVault} onMissing={reportMissing} />
            {/key}
        </div>
    {:else}
        <p class="text-center text-muted-foreground">Loading vault...</p>
    {/if}
</div>
