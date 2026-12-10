<script lang="ts">
    import { handleNativeFetchCallback } from "@ofsdk/native-fetch";
    import { Alert, Card, Page, PageHeader } from "@ofsdk/ui";
    import { onMount } from "svelte";
    import { page } from "$app/state";

    let callbackError = $state("");

    onMount(() => {
        try {
            handleNativeFetchCallback(page.url.searchParams);
        } catch (err) {
            callbackError = err instanceof Error ? err.message : String(err);
        }
    });
</script>

<Page>
    <PageHeader title="Native callback" />
    {#if callbackError}
        <Card title="Native Callback failed">
            <Alert tone="danger">{callbackError}</Alert>
        </Card>
    {:else}
        <Card tone="subtle">
            <p>Processing native callback...</p>
        </Card>
    {/if}
</Page>
