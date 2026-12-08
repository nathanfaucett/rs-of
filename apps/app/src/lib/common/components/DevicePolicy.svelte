<script lang="ts">
    import type { DeviceInfo } from "@ofsdk/device-client";
    import * as v from "valibot";
    import { deviceApi } from "$lib/common/state/deviceClient.svelte";
    import {
        managementPolicyError,
        managementPolicyStatus,
    } from "$lib/common/state/managementPolicyError";
    import Alert from "$lib/ui/Alert.svelte";
    import Card from "$lib/ui/Card.svelte";
    import Field from "$lib/ui/Field.svelte";

    let { devices }: { devices: DeviceInfo[] } = $props();
    let deviceId = $state("");
    let adminAllowed = $state<boolean | null>();
    let busy = $state(false);
    let error = $state("");
    let statusMessage = $state("");
    const uuid = v.pipe(v.string(), v.uuid());

    async function readRestriction() {
        busy = true;
        error = "";
        statusMessage = "";
        try {
            v.parse(uuid, deviceId);
            const restriction = await deviceApi.getDeviceRestriction({
                deviceId,
            });
            adminAllowed = restriction.adminAllowed;
        } catch (cause) {
            if (managementPolicyStatus(cause) === 404) {
                adminAllowed = null;
            } else {
                error = managementPolicyError(
                    cause,
                    "read the Device restriction",
                );
            }
        } finally {
            busy = false;
        }
    }
    async function updateRestriction(allowed: boolean) {
        if (
            !confirm(
                `${allowed ? "Allow" : "Restrict"} administrative replication for Device ${deviceId}? This does not grant Resource access.`,
            )
        )
            return;
        busy = true;
        error = "";
        statusMessage = "";
        try {
            v.parse(uuid, deviceId);
            await deviceApi.putDeviceRestriction({
                deviceId,
                deviceRestriction: { adminAllowed: allowed },
            });
            adminAllowed = allowed;
            statusMessage =
                "Device restriction updated. This does not grant Resource access or confirm Replica readiness.";
        } catch (cause) {
            error = managementPolicyError(
                cause,
                "update the Device restriction",
            );
        } finally {
            busy = false;
        }
    }
</script>

<Card title="Device replication restriction">
    <div class="flex flex-col gap-3">
        <p>
            Device administration requires the exact Management permission.
            Device approval and restriction do not grant Resource access. SQL
            Selection controls desired placement. Replica readiness is separate
            and is not implied by this policy.
        </p>
        <Field label="Device">
            {#snippet children({
                id,
                "aria-describedby": describedby,
                "aria-invalid": invalid,
                required,
            })}
                <select
                    {id}
                    aria-describedby={describedby}
                    aria-invalid={invalid}
                    {required}
                    bind:value={deviceId}
                    disabled={busy}
                    onchange={() => {
                        adminAllowed = undefined;
                        statusMessage = "";
                        error = "";
                    }}
                >
                    <option value="">Select a Device</option>
                    {#each devices as device (device.id)}
                        <option value={device.id}>
                            {device.name} — {device.id}
                        </option>
                    {/each}
                </select>
            {/snippet}
        </Field>
        <button
            class="btn btn-secondary btn-md"
            type="button"
            onclick={readRestriction}
            disabled={busy || !deviceId}
        >
            Read current restriction
        </button>
        {#if adminAllowed === null}
            <p>No replication policy is set for this Device.</p>
        {:else if adminAllowed !== undefined}
            <p>
                Current administrative replication permission: {adminAllowed
                    ? "allowed"
                    : "restricted"}.
            </p>
        {/if}
        <div class="flex gap-2">
            <button
                class="btn btn-secondary btn-md"
                type="button"
                onclick={() => updateRestriction(false)}
                disabled={busy || !deviceId}
            >
                Restrict replication
            </button>
            <button
                class="btn btn-secondary btn-md"
                type="button"
                onclick={() => updateRestriction(true)}
                disabled={busy || !deviceId}
            >
                Allow replication policy
            </button>
        </div>

        {#if statusMessage}<Alert tone="info">{statusMessage}</Alert>{/if}
        {#if error}<Alert tone="danger">{error}</Alert>{/if}
    </div>
</Card>
