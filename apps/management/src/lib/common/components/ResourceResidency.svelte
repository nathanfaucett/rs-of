<script lang="ts">
    import {
        ResidencyMode,
        ResourcesResidencyApi,
        StorageOwnerConfiguration,
    } from "@ofsdk/storage-client";
    import { Alert, Button, FormField, Input, Select } from "@ofsdk/ui";

    import * as v from "valibot";

    let { filesystemId, storageUrl, onApplied }: { filesystemId: string; storageUrl?: string; onApplied: () => void } = $props();
    let residencyScopeId = $derived(`residency-scope-${filesystemId}`);
    let accessToken = $state("");
    let requestedMode = $state<ResidencyMode>(ResidencyMode.Full);
    let observed = $state.raw<{ id: string; mode: ResidencyMode } | null>(null);
    let busy = $state(false);
    let status = $state("");
    let error = $state("");
    let currentMode = $derived(
        observed?.id === filesystemId ? observed.mode : null,
    );
    const residencyScope =
        "Full downloads missing file content to this Node. Passthrough reads content from an authorized provider.";
    const unavailableMessage =
        "The local Storage owner is unavailable.";

    async function residency(apply: boolean) {
        const id = filesystemId;
        const mode = requestedMode;
        if (busy) return;
        busy = true;
        status = "";
        error = "";
        observed = null;
        try {
            if (!storageUrl)
                throw new Error(
                    "Residency controls require the local desktop owner",
                );
            v.parse(v.pipe(v.string(), v.uuid()), id);
            const token = accessToken.trim();
            if (!token)
                throw new Error(
                    "A Storage-filesystem User token with the required read/write action is required",
                );
            if (
                apply &&
                !confirm(
                    `Set whole filesystem ${id} to ${mode} on this Node? This changes Residency on this Node.`,
                )
            )
                return;
            const api = new ResourcesResidencyApi(
                new StorageOwnerConfiguration({
                    basePath: storageUrl,
                    accessToken: token,
                    fetchApi: fetch,
                }),
            );
            if (apply) {
                await api.putFileSystemResidency(
                    { filesystemId: id, resourceResidency: { mode } },
                    { redirect: "error" },
                );
                observed = { id, mode };
                onApplied();
            } else {
                const result = await api.getFileSystemResidency(
                    { filesystemId: id },
                    { redirect: "error" },
                );
                observed = { id, mode: result.mode };
                status = `Storage reports ${result.mode} for filesystem ${id} on this Node.`;
            }
        } catch (cause) {
            error = `${String(cause)}. No success is claimed. The owner may have retained progress; read current mode or retry with current authorization. Resource denial does not reset this Node's completed setup.`;
        } finally {
            accessToken = "";
            busy = false;
        }
    }
</script>

<fieldset
    disabled={busy || !storageUrl || !filesystemId}
    class="flex flex-col gap-3"
    aria-describedby={residencyScopeId}
>
    <legend>Local whole-filesystem Residency</legend>
    <FormField label="Storage-filesystem User access token">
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
                type="password"
                bind:value={accessToken}
                autocomplete="off"
            />
        {/snippet}
    </FormField>
    <p>
        GET requires read; PUT requires write. The token determines the
        User/Application namespace, independently of the Management fields
        above. It is transient and cleared after every attempt.
    </p>
    <FormField label="Requested mode">
        {#snippet children({
            id,
            "aria-describedby": describedby,
            "aria-invalid": invalid,
            required,
        })}
            <Select
                {id}
                aria-describedby={describedby}
                aria-invalid={invalid}
                {required}
                bind:value={requestedMode}
            >
                <option value={ResidencyMode.Full}>Full</option>
                <option value={ResidencyMode.Passthrough}>Passthrough</option>
            </Select>
        {/snippet}
    </FormField>
    <div class="flex gap-2">
        <Button variant="secondary" size="md" type="button" onclick={() => residency(false)} disabled={!accessToken.trim()}>
            Read current local mode
        </Button>
        <Button variant="secondary" size="md" type="button" onclick={() => residency(true)} disabled={!accessToken.trim()}>
            Apply local Residency
        </Button>
    </div>
</fieldset>
<p id={residencyScopeId}>{residencyScope}</p>
{#if !storageUrl}<Alert tone="info">{unavailableMessage}</Alert>{/if}
{#if currentMode}<Alert tone="info">
        {`Current owner-reported local mode: ${currentMode}.`}
    </Alert>{/if}
{#if status}<Alert tone="info">{status}</Alert>{/if}
{#if error}<Alert tone="danger">{error}</Alert>{/if}
