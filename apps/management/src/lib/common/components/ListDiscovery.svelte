<script lang="ts">
    import { FormField, Input, Select } from "@ofsdk/ui";
    import type { ListOrder } from "$lib/common/state/listDiscovery";

    let {
        listScope,
        fields,
        search = $bindable(),
        order = $bindable(),
    }: {
        listScope: string;
        fields: string;
        search: string;
        order: ListOrder;
    } = $props();
</script>

<div class="grid gap-3 sm:grid-cols-2">
    <FormField label="Search {listScope}" description={fields}>
        {#snippet children(control)}
            <Input type="search" bind:value={search} {...control} />
        {/snippet}
    </FormField>
    <FormField label="Sort {listScope}">
        {#snippet children(control)}
            <Select bind:value={order} {...control}>
                <option value="default">Default order</option>
                <option value="name-asc">Name (A to Z)</option>
                <option value="name-desc">Name (Z to A)</option>
            </Select>
        {/snippet}
    </FormField>
</div>
