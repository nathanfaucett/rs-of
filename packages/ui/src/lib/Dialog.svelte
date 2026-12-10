<script lang="ts" module>
    import type { Snippet } from "svelte";

    export interface DialogProps {
        open?: boolean;
        title: string;
        description?: string;
        onclose?: () => void;
        class?: string;
        children: Snippet;
    }
</script>

<script lang="ts">
    import XIcon from "@lucide/svelte/icons/x";
    import {
        DialogBackdrop,
        DialogClose,
        DialogContent,
        DialogDescription,
        DialogTitle,
        Dialog as SDKDialog,
    } from "@ui-sdk/svelte/dialog";
    import { cn } from "./util/cn";

    let {
        open = $bindable(false),
        title,
        description,
        onclose,
        class: className,
        children,
    }: DialogProps = $props();

    export function show() {
        open = true;
    }

    export function close() {
        open = false;
    }
</script>

<SDKDialog
    bind:open
    onOpenChange={(next: boolean) => {
        if (!next) onclose?.();
    }}
>
    <DialogBackdrop class="fixed inset-0 bg-surface-inverse/60" />
    <DialogContent
        class={cn(
            "fixed inset-0 m-auto h-fit w-full max-w-lg rounded-card border border-line bg-surface p-5 text-ink shadow-lg",
            className,
        )}
    >
        <div class="flex items-start justify-between gap-4">
            <DialogTitle class="text-xl font-semibold">{title}</DialogTitle>
            <DialogClose
                class="btn btn-ghost btn-icon btn-sm shrink-0"
                aria-label="Close"
            >
                <XIcon class="size-5" aria-hidden="true" />
            </DialogClose>
        </div>
        {#if description}
            <DialogDescription class="mt-1 text-sm text-ink-muted">
                {description}
            </DialogDescription>
        {/if}
        <div class="mt-4 flex flex-col gap-4">{@render children()}</div>
    </DialogContent>
</SDKDialog>
