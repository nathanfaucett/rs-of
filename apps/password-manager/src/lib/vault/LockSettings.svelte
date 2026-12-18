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
            ? "Saving applies the timeout now. Chromium can stop the worker and lock the vault sooner."
            : "Saving applies the timeout now and stores it in this encrypted vault. Reload requires your master password."}>
        {#snippet children({ id, "aria-describedby": describedby, "aria-invalid": invalid })}
            <Select
                {id}
                aria-describedby={describedby}
                aria-invalid={invalid}
                value={timeout}
                onchange={(event) => selected = Number(event.currentTarget.value)}
                disabled={busy}>
                {#each LOCK_TIMEOUT_OPTIONS as opt (opt.value)}
                    <option value={opt.value}>{isExtension && opt.value === 0 ? "Browser session (lock when the worker stops)" : opt.label}</option>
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
