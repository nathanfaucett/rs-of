<script lang="ts">
    import { Alert, Button, buttonVariants, Page, PageHeader } from "@ofsdk/ui";

    import { goto } from "$app/navigation";
    import { resolve } from "$app/paths";
    import { page } from "$app/state";

    let retrying = $state(false);
    let retryError = $state("");

    async function retry() {
        retrying = true;
        retryError = "";
        try {
            // Reloading the document would discard the desktop's memory-only session.
            await goto(
                resolve(
                    (page.url.pathname +
                        page.url.search +
                        page.url.hash) as "/",
                ),
                {
                    invalidateAll: true,
                    replaceState: true,
                },
            );
        } catch {
            retryError = "Retry failed. Please try again.";
        } finally {
            retrying = false;
        }
    }
</script>

<svelte:head>
    <title>{page.status} — {page.error?.message ?? "Error"}</title>
</svelte:head>

<Page>
    <PageHeader title={String(page.status)} />
    <Alert tone="danger">
        {page.error?.message ?? "An unexpected error occurred."}
    </Alert>
    {#if page.status === 502 || page.status === 503}
        <Button
            variant="primary"
            size="md"
            type="button"
            onclick={retry}
            disabled={retrying}
        >
            {retrying ? "Retrying…" : "Retry"}
        </Button>
        {#if retryError}
            <Alert tone="danger">{retryError}</Alert>
        {/if}
    {/if}
    <a
        class={buttonVariants({ variant: "secondary", size: "md" })}
        href={resolve("/")}
    >
        Dashboard
    </a>
</Page>
