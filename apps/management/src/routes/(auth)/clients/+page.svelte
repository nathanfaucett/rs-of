<script lang="ts">
    import { Button, Card, FormField, Input, Page, PageHeader } from "@ofsdk/ui";

    import { goto } from "$app/navigation";
    import { resolve } from "$app/paths";

    let clientId = $state("");

    function openClient(event: SubmitEvent) {
        event.preventDefault();
        if (clientId.trim())
            void goto(
                resolve(`/clients/${encodeURIComponent(clientId.trim())}`),
            );
    }
</script>

<Page>
    <PageHeader
        title="Clients"
        description="Create clients from an application. The IdP supports authorized lookup by client ID, not a client directory."
    />

    <Card>
        <form class="flex flex-col gap-4" onsubmit={openClient}>
            <FormField label="Client ID">
                {#snippet children({
                    id,
                    "aria-describedby": describedby,
                    "aria-invalid": invalid,
                    required,
                })}
                    <Input
                        {id}
                        aria-describedby={describedby}
                        aria-invalid={invalid}
                        {required}
                        bind:value={clientId}
                    />
                {/snippet}
            </FormField>
            <div class="flex justify-end">
                <Button variant="primary" size="md" type="submit">Open client</Button>
            </div>
        </form>
    </Card>
</Page>
