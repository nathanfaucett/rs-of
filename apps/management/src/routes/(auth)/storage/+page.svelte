<script lang="ts">
    import { Page, PageHeader } from "@ofsdk/ui";
    import StorageInventory from "$lib/common/components/StorageInventory.svelte";
</script>

<Page>
    <PageHeader
        title="Storage"
        description="Browse registered databases and filesystems by User and Application. Resource contents are not shown."
    />
    <StorageInventory />
</Page>
