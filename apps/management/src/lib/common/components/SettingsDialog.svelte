<script lang="ts">
    import { Dialog } from "@ofsdk/ui";
    import { goto } from "$app/navigation";
    import { resolve } from "$app/paths";
    import ConfigForm from "$lib/common/components/ConfigForm.svelte";
    import { settingsDialog } from "$lib/common/state/settingsDialog.svelte";
    import { isManagementHost } from "$lib/common/util/managementHost";

    async function onSaved(): Promise<void> {
        settingsDialog.hide();
        await goto(resolve("/"), { invalidateAll: true });
    }
</script>

<Dialog
    bind:open={settingsDialog.open}
    title="Settings"
    description="Connect OF Management to your Installation."
    class="max-w-2xl"
>
    <div class="grid gap-4">
        <ConfigForm {onSaved} />
        {#if isManagementHost()}
            <div class="border-t border-border pt-4">
                <h3 class="text-sm font-semibold">Local Node</h3>
                <p class="mt-1 text-sm text-muted-foreground">
                    Recovery and reset controls for this desktop Node live in
                    maintenance.
                </p>
                <a
                    class="mt-2 inline-block text-sm font-medium underline underline-offset-4"
                    href={resolve("/maintenance")}
                >
                    Open Local Node maintenance
                </a>
            </div>
        {/if}
    </div>
</Dialog>
