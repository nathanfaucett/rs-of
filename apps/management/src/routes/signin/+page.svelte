<script lang="ts">
    import { Card, Page, PageHeader } from "@ofsdk/ui";
    import { m } from "$lib/paraglide/messages";
    import SignIn from "./_SignIn.svelte";
</script>

<Page width="narrow">
    <PageHeader title={m.sign_in()} />
    <Card>
        <SignIn />
    </Card>
</Page>
