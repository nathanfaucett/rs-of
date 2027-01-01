<script lang="ts">

import { Alert, Button, FormField, Select } from "@ofsdk/ui";

import { onDestroy } from "svelte";
import { parse } from "valibot";
import { isExtension } from "$lib/shared/runtime";
import { LOCK_TIMEOUT_OPTIONS, type LockSettings, LockSettingsSchema } from "./lock";

let { settings, onsave }: {
    settings: LockSettings;
    onsave: (settings: LockSettings) => Promise<boolean>;
} = $props();
let selected = $state<number | null>(null);
let timeout = $derived(selected ?? settings.timeoutMinutes);
let busy = $state(false);
let feedback = $state("");
let failed = $state(false);
let active = true;
onDestroy(() => { active = false; });

async function save() {
    if (!active || busy) return;
    busy = true;
    feedback = "";
    try {
        const applied = await onsave(parse(LockSettingsSchema, { timeoutMinutes: timeout }));
        if (!active) return;
        selected = null;
        if (applied) {
            failed = false;
            feedback = "Lock settings saved.";
        }
    } catch {
        if (!active) return;
        selected = null;
        failed = true;
        feedback = "Could not confirm the lock settings. The previous timeout is still active. Lock and reopen the vault to check the saved value before you retry.";
    } finally {
        if (active) busy = false;
    }
}
</script>

<div class="flex flex-col gap-4">
    <FormField
        label="Lock after inactivity"
        description={isExtension
            ? "The timeout applies to Password Manager in this browser. Browser session ends when Chrome closes."
            : "The timeout applies to Password Manager on this device. After a reload, you need your master password."}>
        {#snippet children({ id, "aria-describedby": describedby, "aria-invalid": invalid })}
            <Select
                {id}
                aria-describedby={describedby}
                aria-invalid={invalid}
                value={timeout}
                onchange={(event) => selected = Number(event.currentTarget.value)}
                disabled={busy}>
                {#each LOCK_TIMEOUT_OPTIONS as opt (opt.value)}
                    <option value={opt.value}>{opt.label}</option>
                {/each}
            </Select>
        {/snippet}
    </FormField>
    <div>
        <Button variant="secondary" size="md" type="button" disabled={busy} onclick={() => void save()}>{busy ? "Saving lock settings…" : "Save lock settings"}</Button>
    </div>
    {#if feedback}
        <Alert tone={failed ? "danger" : "success"}>{feedback}</Alert>
    {/if}
</div>
