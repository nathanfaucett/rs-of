<script lang="ts">
    import { Alert, Button, FormField, Input } from "@ofsdk/ui";

    import { invoke } from "@tauri-apps/api/core";
    import { onDestroy } from "svelte";
    import { isManagementHost } from "$lib/common/util/managementHost";
    import { resetDevice, usesRemoteApis } from "../state/setupClient.svelte";

    let busy = $state(false);
    let message = $state("");
    let confirmation = $state("");
    function requireBundled() {
        if (!isManagementHost() || usesRemoteApis())
            throw new Error(
                "Selected remote APIs cannot use local host recovery",
            );
    }
    async function recover() {
        busy = true;
        message = "Recovering exact retained references…";
        try {
            requireBundled();
            await invoke("recover_reset_references");
            message =
                "Exact reset references recovered, not domain trust. Retry reset explicitly.";
        } catch (cause) {
            message = String(cause);
        } finally {
            busy = false;
        }
    }
    async function reset() {
        if (confirmation !== "RESET") return;
        busy = true;
        message = "Stopping local services and cleaning up this Node…";
        try {
            requireBundled();
            await resetDevice();
            message = "Local cleanup complete.";
        } catch (cause) {
            message = `${String(cause)}. Cleanup is not confirmed complete. Preserve original evidence and retry this same reset explicitly.`;
        } finally {
            busy = false;
            confirmation = "";
        }
    }
    onDestroy(() => {
        confirmation = "";
    });
</script>

<section aria-labelledby="native-recovery-heading" class="flex flex-col gap-3">
    <h2 id="native-recovery-heading">Local Node maintenance</h2>
    <p>
        Reset deletes this Node's local data, identity and protected
        credentials. It does not erase other Nodes or remove OS certificate
        trust.
        Failed cleanup retains original evidence for exact retry; do not delete
        locks or manifests manually.
    </p>
    <details>
        <summary>Advanced exact-reference recovery</summary>
        <p>
            Restore only missing exact backed-up reset references. This cannot
            repair identity, keys or trust, replace missing evidence, or
            overwrite conflicting evidence. Recovery does not run reset.
        </p>
        <Button variant="secondary" size="md" type="button" onclick={recover} disabled={busy}>Recover reset references</Button>
    </details>
    <FormField label="Type RESET to confirm">
        {#snippet children({
            id,
            "aria-describedby": describedby,
            "aria-invalid": invalid,
            required,
        })}
            <Input
                {id}
                aria-describedby={describedby}
                aria-invalid={invalid}
                {required}
                bind:value={confirmation}
                autocomplete="off"
                disabled={busy}
            />
        {/snippet}
    </FormField>
    <Button variant="destructive" size="md" type="button" onclick={reset} disabled={busy || confirmation !== "RESET"}>Reset bundled Node explicitly</Button>
    {#if message}<Alert tone="info">{message}</Alert>{/if}
</section>
