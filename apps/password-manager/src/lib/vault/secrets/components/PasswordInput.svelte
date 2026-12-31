<script lang="ts">
import { Eye, EyeOff, WandSparkles } from "@lucide/svelte";
import { Button, Input, Textarea } from "@ofsdk/ui";
import type { HTMLInputAttributes } from "svelte/elements";
import CopyButton from "./CopyButton.svelte";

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
</script>

<div class="min-w-0 grow">
    <div class={["relative", rows === undefined && "grid items-center"]}>
        {#if rows === undefined}
            <Input {...control} type={revealed ? "text" : "password"} bind:value
                {autocomplete} {disabled} spellcheck="false" autocapitalize="off" class={["col-start-1 row-start-1 w-full", onGenerate ? "pr-36" : "pr-24"]} />
        {:else if revealed}
            <Textarea {...control} {@attach (element) => element.focus()} bind:value {rows} {autocomplete} {disabled}
                spellcheck="false" autocapitalize="off" class="w-full"></Textarea>
        {:else}
            <p class="mb-0">{value ? "••••••••" : "Not set"}</p>
        {/if}
        <div class={rows === undefined ? "col-start-1 row-start-1 flex items-center justify-self-end pr-1" : "flex flex-wrap gap-2"}>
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
            <CopyButton {label} value={value ?? ""} secret disabled={disabled || !value} class="h-9 w-11 p-0" messageClass="right-0 bottom-full mb-1" />
        </div>
    </div>
</div>
