<script lang="ts">
    import { Alert, buttonVariants, Page, PageHeader } from "@ofsdk/ui";
    import { resolve } from "$app/paths";
    import NativeSetupRecovery from "$lib/common/components/NativeSetupRecovery.svelte";
    import { usesRemoteApis } from "$lib/common/state/setupClient.svelte";
    import { isManagementHost } from "$lib/common/util/managementHost";
</script>

<Page>
    <PageHeader title="Maintenance" />
    <a
        href={resolve("/setup")}
        class={buttonVariants({ variant: "default", size: "md" })}
    >
        Return to setup and connection status
    </a>
    {#if isManagementHost() && !usesRemoteApis()}
        <NativeSetupRecovery />
    {:else}
        <Alert tone="info">
            Local maintenance requires the desktop with bundled services
            selected. Remote owners require their own protected host
            maintenance; this page cannot reset them.
        </Alert>
        <a href={resolve("/config")}>Connection settings</a>
    {/if}
</Page>
