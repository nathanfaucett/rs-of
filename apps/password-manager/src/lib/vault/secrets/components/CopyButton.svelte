<script lang="ts">
import { Copy } from "@lucide/svelte";
import { Button } from "@ofsdk/ui";
import { type CopyResult, clipboardFeedback, copyValue } from "../clipboard";

let { label, value, secret, icon: Icon = Copy, disabled = false, class: className = "size-11 p-0", messageClass = "top-0 right-0" }: {
    label: string;
    value: string;
    /** The app clears a copied secret from the clipboard where the platform permits it. */
    secret: boolean;
    /** Tells copy buttons apart when they are next to each other. */
    icon?: typeof Copy;
    disabled?: boolean;
    class?: string;
    /** Places the message in the nearest `relative` ancestor. Keep it clear of other values and buttons. */
    messageClass?: string;
} = $props();

const messageDuration = 5_000;
let copying = false;
let copied = $state<CopyResult | null>(null);
let timer: ReturnType<typeof setTimeout> | undefined;

async function copy() {
    if (copying) return;
    copying = true;
    clearTimeout(timer);
    copied = null;
    copied = await copyValue(value, secret);
    copying = false;
    timer = setTimeout(() => { copied = null; }, messageDuration);
}
</script>

<Button variant="ghost" size="icon" class={className} type="button" aria-label={`Copy ${label}`} title={`Copy ${label}`}
    {disabled} onclick={() => void copy()}>
    <Icon class="size-5" aria-hidden="true" />
</Button>
<span aria-live="polite" class={["pointer-events-none absolute z-10 max-w-full text-xs", messageClass,
    copied !== null && "rounded-md border bg-popover px-2 py-0.5 shadow-sm",
    copied === "failed" ? "text-destructive" : "text-popover-foreground"]}>{copied === null ? "" : clipboardFeedback(copied)}</span>
