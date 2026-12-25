<script lang="ts" module>
    export interface DropdownMenuItem {
        value: string;
        label: string;
        danger?: boolean;
    }
</script>

<script lang="ts">
    import {
        Menu,
        MenuContent,
        MenuItem,
        MenuTrigger,
    } from "@ui-sdk/svelte/menu";
    import type { Snippet } from "svelte";
    import { cn } from "./util/cn";

    let {
        items,
        label,
        disabled,
        class: className,
        trigger,
        onselect,
    }: {
        items: DropdownMenuItem[];
        label: string;
        disabled?: boolean;
        class?: string;
        trigger: Snippet;
        onselect: (value: string, button: HTMLButtonElement) => void;
    } = $props();
    let button: HTMLButtonElement;
</script>

<Menu
    presentation="popover"
    modal={false}
    onAction={(value) => onselect(value, button)}
>
    <MenuTrigger {disabled}>
        {#snippet render({ props })}
            <button
                type="button"
                {...props}
                bind:this={button}
                class={className}
                aria-label={label}
            >
                {@render trigger()}
            </button>
        {/snippet}
    </MenuTrigger>
    <MenuContent
        align="end"
        sideOffset={4}
        collisionPadding={8}
        class="z-50 min-w-40 rounded-lg border border-border bg-card p-1 text-card-foreground shadow-lg"
    >
        {#each items as item (item.value)}
            <MenuItem
                value={item.value}
                class={cn(
                    "cursor-pointer rounded-md px-3 py-2 text-sm outline-none hover:bg-accent focus:bg-accent data-[highlighted]:bg-accent",
                    item.danger && "text-destructive",
                )}
            >
                {item.label}
            </MenuItem>
        {/each}
    </MenuContent>
</Menu>
