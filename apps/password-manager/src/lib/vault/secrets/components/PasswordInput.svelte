<script lang="ts">
import { Copy, Eye, EyeOff, WandSparkles } from "@lucide/svelte";
import { Button, Input, Textarea } from "@ofsdk/ui";;

import { onDestroy } from "svelte";
import type { HTMLInputAttributes } from "svelte/elements";
import { clipboardFeedback, copyValue } from "../clipboard";

type Props = Pick<
    HTMLInputAttributes,
    "id" | "required" | "aria-describedby" | "aria-invalid"
> & {
    label: string;
    value: string | null;
    disabled?: boolean;
    autocomplete?: HTMLInputAttributes["autocomplete"];
    rows?: number | undefined;
    /** Fills the field with a new password and returns what it wrote. */
    onGenerate?: () => string;
};

let { label, value = $bindable(), disabled = false, autocomplete = "off", rows, onGenerate, ...control }: Props = $props();
let revealed = $state(false);
let copying = $state(false);
let copied = $state<boolean | null>(null);
let active = true;
onDestroy(() => { active = false; });

async function copy() {
    if (copying || !value) return;
    copying = true;
    copied = null;
    const result = await copyValue(value);
    if (active) {
        copied = result;
        copying = false;
    }
}
</script>

<div class="min-w-0 grow">
    <div class="relative">
        {#if rows === undefined}
            <Input {...control} type={revealed ? "text" : "password"} bind:value
                {autocomplete} {disabled} spellcheck="false" autocapitalize="off" class="w-full {onGenerate ? 'pr-28' : 'pr-20'}" />
        {:else if revealed}
            <Textarea {...control} {@attach (element) => element.focus()} bind:value {rows} {autocomplete} {disabled}
                spellcheck="false" autocapitalize="off" class="w-full"></Textarea>
        {:else}
            <p class="mb-0">{value ? "••••••••" : "Not set"}</p>
        {/if}
        <div class={rows === undefined ? "absolute inset-y-0 right-0 flex items-center gap-1 pr-1" : "flex flex-wrap gap-2"}>
            <Button variant="ghost" size="sm" type="button" onclick={copy} aria-label={`Copy ${label}`} disabled={disabled || copying || !value}>
                <Copy class="size-5" />
            </Button>
            {#if onGenerate && rows === undefined}
                <Button variant="ghost" size="sm" type="button" aria-label={`Generate ${label}`} {disabled}
                    onclick={() => { value = onGenerate(); revealed = true; }}>
                    <WandSparkles class="size-5" />
                </Button>
            {/if}
            <Button variant="ghost" size="sm" type="button" onclick={() => revealed = !revealed} aria-label={`${revealed ? "Hide" : "Show"} ${label}`} aria-pressed={revealed} {disabled}>
                {#if revealed}<EyeOff class="size-5" />{:else}<Eye class="size-5" />{/if}
                {#if rows !== undefined}{revealed ? "Hide" : "Show"} {label}{/if}
            </Button>
        </div>
    </div>
    {#if copied !== null}<p role={copied ? "status" : "alert"}>{clipboardFeedback(copied)}</p>{/if}
</div>
