<script lang="ts">
import { Eye, EyeOff } from "@lucide/svelte";
import { Button, FormField, Input } from "@ofsdk/ui";
import type { HTMLInputAttributes } from "svelte/elements";

type Props = {
    id: string;
    label: string;
    /** Names the value in the Show and Hide buttons. */
    toggleLabel: string;
    value: string;
    autocomplete: HTMLInputAttributes["autocomplete"];
    description?: string;
    issue?: string | undefined;
    disabled?: boolean;
};

let { id, label, toggleLabel, value = $bindable(), autocomplete, description, issue, disabled = false }: Props = $props();
let visible = $state(false);
</script>

<FormField {id} {label} {...description ? { description } : {}} issues={issue ? [{ message: issue }] : []} required>
    {#snippet children(control)}
        <div class="flex gap-2">
            <Input {...control} bind:value type={visible ? "text" : "password"} {autocomplete} {disabled} spellcheck="false" autocapitalize="off" class="min-w-0 flex-1" />
            <Button
                variant="ghost" size="md" class="self-end" type="button" {disabled}
                aria-label={`${visible ? "Hide" : "Show"} ${toggleLabel}`}
                aria-pressed={visible}
                onclick={() => visible = !visible}>
                {#if visible}<EyeOff class="size-5" />{:else}<Eye class="size-5" />{/if}
            </Button>
        </div>
    {/snippet}
</FormField>
