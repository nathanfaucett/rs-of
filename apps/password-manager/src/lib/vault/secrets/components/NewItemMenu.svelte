<script lang="ts">
    import { buttonVariants, DropdownMenu } from "@ofsdk/ui";
    import { secretKindLabels, secretKinds } from "../secret";
    import type { EditableKind } from "../secret-draft";

    let { disabled, onselect }: { disabled: boolean; onselect: (kind: EditableKind) => void } = $props();

    const items = secretKinds.map((kind) => ({
        value: kind,
        label: `New ${kind === "sshKey" ? secretKindLabels[kind] : secretKindLabels[kind].toLowerCase()}`,
    }));
</script>

<DropdownMenu {items} {disabled} label="New item" class={buttonVariants({ variant: "primary", size: "md" })}
    onselect={(value) => {
        const kind = secretKinds.find((kind) => kind === value);
        if (kind) onselect(kind);
    }}>
    {#snippet trigger()}New item{/snippet}
</DropdownMenu>
