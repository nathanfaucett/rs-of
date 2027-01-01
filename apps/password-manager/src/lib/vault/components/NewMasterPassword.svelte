<script lang="ts">
import { WandSparkles } from "@lucide/svelte";
import { Alert, Button } from "@ofsdk/ui";
import { generatePassphrase, MINIMUM_MASTER_PASSWORD_LENGTH, masterPasswordIssue } from "$lib/vault/master-password";
import MasterPasswordField from "./MasterPasswordField.svelte";

type Props = { label: string; confirmLabel: string; value: string; readOnly?: boolean };

let { label, confirmLabel, value = $bindable(), readOnly = false }: Props = $props();
let confirmation = $state("");
let passphrase = $state("");
let issue = $state<string>();
let confirmIssue = $state<string>();

/** Shows what to correct. Returns true if the new master password can be used. */
export async function validate(acceptWeak = false): Promise<boolean> {
    issue = acceptWeak ? undefined : await masterPasswordIssue(value);
    confirmIssue = value === confirmation ? undefined : "The passwords do not match.";
    return !issue && !confirmIssue;
}

export function reset() {
    value = confirmation = passphrase = "";
    clearIssues();
}

function clearIssues() {
    issue = confirmIssue = undefined;
}

function generate() {
    if (readOnly) return;
    reset();
    value = passphrase = generatePassphrase();
}
</script>

<div class="grid gap-4" oninput={clearIssues}>
    <MasterPasswordField
        id="new-master-password" {label} toggleLabel="master password" autocomplete="new-password"
        description={`Use at least ${MINIMUM_MASTER_PASSWORD_LENGTH} characters. Several uncommon words work well.`}
        bind:value {issue} {readOnly} />
    <Button variant="secondary" class="flex w-fit items-center gap-2" type="button" onclick={generate}>
        <WandSparkles class="size-4" aria-hidden="true" /> Generate passphrase
    </Button>
    {#if passphrase && value === passphrase}
        <Alert tone="info" title="Save this passphrase">
            <p class="font-mono text-base">{passphrase}</p>
            <p>Write it down or store it in a safe place, then enter it again below. It cannot be reset.</p>
        </Alert>
    {/if}
    <MasterPasswordField
        id="confirm" label={confirmLabel} toggleLabel="confirmation password" autocomplete="new-password"
        bind:value={confirmation} issue={confirmIssue} {readOnly} />
</div>
