<script lang="ts" module>
    import type { Snippet } from "svelte";

    export interface ConfirmDialogProps {
        open?: boolean;
        title: string;
        description?: string;
        /** Extra detail, such as what the action affects, above the buttons. */
        details?: Snippet;
        confirmLabel?: string;
        cancelLabel?: string;
        busy?: boolean;
        onconfirm: () => void;
        onclose?: () => void;
        /** Where focus goes after the dialog closes. Without an element, focus returns to the opener. */
        finalFocus?: () => HTMLElement | null | undefined;
    }
</script>

<script lang="ts">
    import Button from "./Button.svelte";
    import Dialog from "./Dialog.svelte";

    let {
        open = $bindable(false),
        title,
        description,
        details,
        confirmLabel = "Confirm",
        cancelLabel = "Cancel",
        busy = false,
        onconfirm,
        onclose,
        finalFocus,
    }: ConfirmDialogProps = $props();

    /** Declining closes the dialog and leaves the record unchanged. */
    function decline() {
        open = false;
        onclose?.();
    }
</script>

<Dialog bind:open {title} {description} {onclose} {finalFocus} class="max-w-md">
    {#if open}
        {@render details?.()}
        <div class="flex flex-wrap justify-end gap-2">
            <Button
                variant="secondary"
                size="md"
                type="button"
                disabled={busy}
                onclick={decline}
            >
                {cancelLabel}
            </Button>
            <Button
                variant="destructive"
                size="md"
                type="button"
                disabled={busy}
                onclick={() => onconfirm()}
            >
                {confirmLabel}
            </Button>
        </div>
    {/if}
</Dialog>
