<script lang="ts">
    import { buttonVariants, Card, Page, PageHeader } from "@ofsdk/ui";
    import { resolve } from "$app/paths";
</script>

<Page>
    <PageHeader
        title="Roles"
        description="Select an application to create, update, or remove roles."
    />

    <Card title="Roles are managed per application">
        <a
            class={buttonVariants({ variant: "default", size: "md" })}
            href={resolve("/applications")}
        >
            Go to applications
        </a>
    </Card>
</Page>
