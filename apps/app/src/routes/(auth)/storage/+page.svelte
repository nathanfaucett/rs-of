<script lang="ts">
    import StorageInventory from "$lib/common/components/StorageInventory.svelte";
    import { Page, PageHeader } from "$lib/ui";
</script>

<Page>
    <PageHeader
        title="Storage"
        description="Browse registered databases and filesystems by User and Application. Resource contents are not shown."
    />
    <StorageInventory />
</Page>
