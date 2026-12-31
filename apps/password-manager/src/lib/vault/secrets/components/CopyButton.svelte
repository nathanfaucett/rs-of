<script lang="ts">
import { Copy } from "@lucide/svelte";
import { Button } from "@ofsdk/ui";
import { clipboardFeedback, copyValue } from "../clipboard";

let { label, value, disabled = false, class: className = "size-11 p-0" }: {
    label: string;
    value: string;
    disabled?: boolean;
    class?: string;
} = $props();

const messageDuration = 5_000;
let copying = false;
let copied = $state<boolean | null>(null);
let timer: ReturnType<typeof setTimeout> | undefined;

async function copy() {
    if (copying) return;
    copying = true;
    clearTimeout(timer);
    copied = null;
    copied = await copyValue(value);
    copying = false;
    timer = setTimeout(() => { copied = null; }, messageDuration);
}
</script>

<!-- The message floats below the nearest `relative` ancestor, so it does not move other content. -->
<Button variant="ghost" size="icon" class={className} type="button" aria-label={`Copy ${label}`} title={`Copy ${label}`}
    {disabled} onclick={() => void copy()}>
    <Copy class="size-5" aria-hidden="true" />
</Button>
<span aria-live="polite" class={["pointer-events-none absolute top-full right-0 z-10 max-w-full text-sm",
    copied !== null && "rounded-md border bg-popover px-3 py-1.5 shadow-md",
    copied === false ? "text-destructive" : "text-popover-foreground"]}>{copied === null ? "" : clipboardFeedback(copied)}</span>
