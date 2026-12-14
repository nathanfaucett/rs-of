<script lang="ts">
    import ArrowLeft from "@lucide/svelte/icons/arrow-left";
    import { Card, Page, PageHeader } from "@ofsdk/ui";
    import { isTauri } from "@tauri-apps/api/core";
    import { goto } from "$app/navigation";
    import { resolve } from "$app/paths";
    import ConfigForm from "$lib/common/components/ConfigForm.svelte";
</script>

<Page width="narrow">
    <a
        href={resolve("/")}
        class="flex min-h-11 w-fit items-center gap-2 text-sm font-medium text-muted-foreground hover:text-foreground"
    >
        <ArrowLeft size={16} aria-hidden="true" />
        Back to app
    </a>
    <PageHeader
        title="Settings"
        description="Connect OF Management to your Installation."
    />
    <Card title="Service connection">
        <ConfigForm onSaved={() => void goto(resolve("/"))} />
    </Card>
    {#if isTauri()}
        <Card title="Local Node">
            <p class="mb-3 text-sm text-muted-foreground">
                View recovery and reset controls for this desktop Node.
            </p>
            <a
                class="text-sm font-medium underline underline-offset-4"
                href={resolve("/maintenance")}
            >
                Open Local Node maintenance
            </a>
        </Card>
    {/if}
</Page>
