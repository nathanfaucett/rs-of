<script lang="ts">
import { Eye, EyeOff } from "@lucide/svelte";
import { Button } from "@ofsdk/ui";
import type { Snippet } from "svelte";
import CopyButton from "./CopyButton.svelte";

let { label, value, protected: protectedValue = true, actions }: {
    label: string;
    value: string | null | undefined;
    protected?: boolean;
    actions?: Snippet;
} = $props();

let revealed = $state(false);
const revealLabel = $derived(`${revealed ? "Hide" : "Show"} ${label}`);
</script>

<fieldset class="relative min-w-0">
    <legend class="mb-0 max-w-full wrap-anywhere text-sm font-medium text-muted-foreground">{label}</legend>
    <div class="flex flex-wrap items-start gap-x-2">
        <p class="mb-0 min-w-0 flex-[1_1_5rem] py-2.5 whitespace-pre-wrap break-all">{value == null ? "Not set" : value === "" ? "Empty value" : protectedValue && !revealed ? "••••••••" : value}</p>
        {#if value}
            <div class="ml-auto flex shrink-0">
                {#if protectedValue}
                    <Button variant="ghost" size="icon" class="size-11 p-0" type="button" aria-label={revealLabel} title={revealLabel}
                        aria-pressed={revealed} onclick={() => revealed = !revealed}>
                        {#if revealed}<EyeOff class="size-5" aria-hidden="true" />{:else}<Eye class="size-5" aria-hidden="true" />{/if}
                    </Button>
                {/if}
                {@render actions?.()}
                <!-- A fieldset starts its positioning area at the middle of the legend. -->
                <CopyButton {label} {value} secret={protectedValue} messageClass="-top-2.5 right-0" />
            </div>
        {/if}
    </div>
</fieldset>
