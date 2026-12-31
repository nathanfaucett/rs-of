<script lang="ts">
import { ArrowLeft } from "@lucide/svelte";
import { Button, PageHeader } from "@ofsdk/ui";;

import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { notifications } from "$lib/shared/state/notifications.svelte";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import SecretEditor from "$lib/vault/secrets/components/SecretEditor.svelte";

let { params } = $props();
let vaultData = $derived(vaultStateModule.vaultData);

function returnToVault() {
    void goto(resolve("/vault"));
}

function reportMissing() {
    notifications.add("Item not found", "It is not in this vault, or it is in Trash.", "error");
    void goto(resolve("/vault"), { replaceState: true });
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
                <SecretEditor vault={vaultData.vault} recordId={params.id} onExit={returnToVault} onMissing={reportMissing} />
            {/key}
        </div>
    {:else}
        <p class="text-center text-muted-foreground">Loading vault...</p>
    {/if}
</div>
