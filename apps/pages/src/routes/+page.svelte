<script lang="ts">
    import { buttonVariants, Card, Page, PageHeader } from "@ofsdk/ui";
    import { onMount } from "svelte";

    import { formatBytes } from "$lib/formatBytes";

    type PagesDownload = {
        label: string;
        href: string;
        bytes?: number;
    };

    type PagesApp = {
        id: string;
        title: string;
        summary: string;
        webUrl: string | null;
        downloads: PagesDownload[];
    };

    type PagesData = {
        apps: PagesApp[];
    };

    const baseUrl = import.meta.env.BASE_URL;
    const absoluteUrl = /^[a-z][a-z0-9+.-]*:\/\//i;

    /** Pages paths are relative to the site root, the same base as this app. */
    function siteUrl(path: string): string {
        return absoluteUrl.test(path) ? path : `${baseUrl}${path}`;
    }

    function downloadLabel(download: PagesDownload): string {
        if (download.bytes === undefined) return download.label;
        return `${download.label} (${formatBytes(download.bytes)})`;
    }

    let apps = $state<PagesApp[]>([]);
    let loaded = $state(false);
    let error = $state("");

    onMount(async () => {
        try {
            const response = await fetch(siteUrl("apps.json"));
            if (!response.ok) {
                error = `The application list is unavailable (HTTP ${response.status}).`;
                return;
            }
            const data = (await response.json()) as PagesData;
            apps = data.apps;
        } catch (cause: unknown) {
            error =
                cause instanceof Error
                    ? cause.message
                    : "Failed to load applications.";
        } finally {
            loaded = true;
        }
    });
</script>

<Page width="narrow">
    <PageHeader
        title="of applications"
        description="Local-first applications from the of project."
    />

    {#if error}
        <Card tone="danger">
            <p class="mb-0">{error}</p>
        </Card>
    {:else if !loaded}
        <Card tone="subtle">
            <p class="mb-0">Loading applications…</p>
        </Card>
    {:else if apps.length === 0}
        <Card tone="subtle">
            <p class="mb-0">No applications are published.</p>
        </Card>
    {:else}
        {#each apps as app (app.id)}
            <Card title={app.title}>
                {#snippet actions()}
                    {#if app.webUrl}
                        <a
                            class={buttonVariants({
                                variant: "default",
                                size: "md",
                            })}
                            href={siteUrl(app.webUrl)}
                        >
                            Open web app
                        </a>
                    {/if}
                {/snippet}

                <p class="mb-4 text-sm text-muted-foreground">{app.summary}</p>

                {#if app.downloads.length > 0}
                    <div class="flex flex-wrap items-center gap-2 border-t border-border pt-4">
                        {#each app.downloads as download (download.href)}
                            <a
                                class={buttonVariants({
                                    variant: "secondary",
                                    size: "md",
                                })}
                                href={siteUrl(download.href)}
                            >
                                Download {downloadLabel(download)}
                            </a>
                        {/each}
                    </div>
                {/if}
            </Card>
        {/each}
    {/if}
</Page>
