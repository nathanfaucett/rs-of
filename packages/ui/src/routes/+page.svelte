<script lang="ts">
    import { onMount } from "svelte";
    import { buttonVariants, Card, Page, PageHeader } from "$lib/index.js";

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

    let apps = $state<PagesApp[]>([]);
    let mode = $state<"loading" | "published" | "showcase">("loading");
    let error = $state("");

    onMount(async () => {
        try {
            const response = await fetch("apps.json");
            if (!response.ok) {
                mode = "showcase";
                return;
            }
            const data = (await response.json()) as PagesData;
            apps = data.apps;
            mode = "published";
        } catch (cause: unknown) {
            error =
                cause instanceof Error
                    ? cause.message
                    : "Failed to load applications.";
            mode = "showcase";
        }
    });

    function formatBytes(bytes: number): string {
        if (bytes < 1024) return `${bytes} B`;
        const mb = bytes / 1024 / 1024;
        if (mb >= 1) return `${mb.toFixed(1)} MB`;
        return `${Math.round(bytes / 1024)} KB`;
    }
</script>

<Page width="narrow">
    {#if mode === "loading"}
        <PageHeader
            title="Applications"
            description="Loading published applications…"
        />
        <Card>
            <p class="mb-0">Loading applications…</p>
        </Card>
    {:else if mode === "published"}
        <PageHeader
            title="of applications"
            description="Local-first applications from the of project."
        />

        {#if apps.length === 0}
            <Card tone="subtle">
                <p class="mb-0">No applications are published.</p>
            </Card>
        {:else}
            {#each apps as app (app.id)}
                <Card title={app.title} description={app.summary}>
                    {#snippet actions()}
                        {#if app.webUrl}
                            <a
                                class={buttonVariants({
                                    variant: "default",
                                    size: "md",
                                })}
                                href={app.webUrl}
                            >
                                Open web app
                            </a>
                        {/if}
                        {#each app.downloads as download (download.href)}
                            <a
                                class={buttonVariants({
                                    variant: "secondary",
                                    size: "md",
                                })}
                                href={download.href}
                            >
                                Download {download.label}{download.bytes ===
                                undefined
                                    ? ""
                                    : ` (${formatBytes(download.bytes)})`}
                            </a>
                        {/each}
                    {/snippet}

                    {#if app.downloads.length > 0}
                        <p class="mb-0 text-sm text-muted-foreground">
                            Downloads are also listed as buttons for this
                            application.
                        </p>
                    {/if}
                </Card>
            {/each}
        {/if}
    {:else}
        <PageHeader
            title="@ofsdk/ui"
            description="Shared UI components, tokens, and base styles."
        />
        <Card>
            <p class="mb-0">
                This package build is not the Pages index. Build the Pages index
                from the repository root with `pnpm pages:build`.
            </p>
            {#if error}<p class="mb-0 text-sm text-destructive">{error}</p>{/if}
        </Card>
    {/if}
</Page>
