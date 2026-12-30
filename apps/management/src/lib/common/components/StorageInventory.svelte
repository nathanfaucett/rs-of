<script lang="ts">
    import { type DeviceInfo, DeviceState } from "@ofsdk/device-client";
    import {
        Configuration,
        type ReplicaReadiness,
        ResourceKind,
        ResourcesApi,
        type Selection,
        SelectionsApi,
        type StorageInventoryResponse,
    } from "@ofsdk/storage-client/generated";
    import { Alert, Button, Card, FormField, Select } from "@ofsdk/ui";

    import { invoke } from "@tauri-apps/api/core";
    import { onMount } from "svelte";
    import { listDevices } from "$lib/common/state/devices.svelte";
    import {
        type Application,
        idpAdministration,
    } from "$lib/common/state/idpAdministration";
    import {
        getIdpApiUrl,
        idpApi,
        ownerAccessToken,
    } from "$lib/common/state/idpClient.svelte";
    import {
        formatReplicaReadiness,
        indexSelectionReadiness,
        selectionReadinessKey,
    } from "$lib/common/state/replicaReadiness";
    import { readNodeDescriptor } from "$lib/common/state/serviceApi";
    import { setupBase } from "$lib/common/state/setupApi";
    import { getStorageApiUrl } from "$lib/common/state/storageApiUrl.svelte";
    import { isManagementHost } from "$lib/common/util/managementHost";
    import ResourceResidency from "./ResourceResidency.svelte";

    let users = $state<
        {
            sub: string;
            name?: string | null;
            preferredUsername?: string | null;
            email?: string | null;
        }[]
    >([]);
    let applications = $state<Application[]>([]);
    let devices = $state.raw<DeviceInfo[]>([]);
    let approvedDevices = $derived(
        devices.filter((device) => device.state === DeviceState.Approved),
    );
    let userId = $state("");
    let applicationId = $state("");
    let deviceId = $state("");
    let items = $state.raw<StorageInventoryResponse["items"]>([]);
    let selections = $state.raw<Selection[]>([]);
    let readinessByKey = $state.raw<Map<string, ReplicaReadiness>>(new Map());
    let selectionLoading = $state(false);
    let selectionNotice = $state("");
    let selectionError = $state("");
    let selectionBusyId = $state("");
    let offset = $state(0);
    let hasMore = $state(false);
    let loading = $state(false);
    let unauthorized = $state(false);
    let denied = $state(false);
    let unavailable = $state(false);

    let localStorageUrl = $state<string>();
    let generation = 0;
    let selectionGeneration = 0;
    const pageSize = 50;
    const typeLabels = {
        [ResourceKind.Sql]: "SQL database",
        [ResourceKind.Kv]: "KV store",
        [ResourceKind.Filesystem]: "Filesystem",
    } satisfies Record<ResourceKind, string>;

    const configuration = new Configuration({
        get basePath() {
            return getStorageApiUrl() ?? undefined;
        },
        accessToken: () => ownerAccessToken("idp-management"),
    });
    const api = new ResourcesApi(configuration);
    const selectionsApi = new SelectionsApi(configuration);
    const localSelectionsApi = new SelectionsApi(new Configuration({
        get basePath() {
            return localStorageUrl;
        },
        accessToken: () => ownerAccessToken("idp-management"),
    }));

    async function findLocalStorage() {
        if (!isManagementHost()) return;
        const origin = setupBase(await invoke<string>("get_localhost_server_base_url"));
        const descriptor = await readNodeDescriptor(origin);
        if (
            descriptor?.state === "ready" &&
            descriptor.idp === getIdpApiUrl()?.replace(/\/$/, "") &&
            descriptor.storage === `${origin}/storage`
        ) {
            localStorageUrl = descriptor.storage;
        }
    }

    async function loadSelectors() {
        loading = true;
        const [foundUsers, foundApplications, foundDevices] = await Promise.all(
            [
                (async () => {
                    const result: typeof users = [];
                    for (let offset = 0; ; offset += 100) {
                        const page = await idpApi.listUsers({
                            offset,
                            limit: 100,
                        });
                        result.push(
                            ...page.map(
                                ({ sub, name, preferredUsername, email }) => ({
                                    sub,
                                    name: name ?? null,
                                    preferredUsername:
                                        preferredUsername ?? null,
                                    email: email ?? null,
                                }),
                            ),
                        );
                        if (page.length < 100) break;
                    }
                    return result;
                })(),
                (async () => {
                    const result: Application[] = [];
                    for (let offset = 0; ; offset += 100) {
                        const page = await idpAdministration.listApplications({
                            offset,
                            limit: 100,
                        });
                        result.push(...page);
                        if (page.length < 100) break;
                    }
                    return result;
                })(),
                listDevices(),
            ],
        );
        users = foundUsers;
        applications = foundApplications;
        devices = foundDevices;
        userId = "";
        applicationId = "";
        deviceId = "";
        await loadInventory();
    }

    async function loadInventory() {
        const requestGeneration = ++generation;
        selectionNotice = "";
        items = [];
        hasMore = false;
        unauthorized = false;
        denied = false;
        unavailable = false;
        offset = 0;
        if (!userId || !applicationId) {
            selections = [];
            selectionError = "";
            selectionLoading = false;
            selectionGeneration += 1;
            loading = false;
            return;
        }
        loading = true;
        try {
            const response = await api.listStorageInventory({
                userId,
                applicationId,
                offset,
                limit: pageSize,
            });
            if (requestGeneration !== generation) return;
            items = response.items;
            hasMore = response.hasMore;
        } catch (cause) {
            if (requestGeneration !== generation) return;
            const status =
                typeof cause === "object" &&
                cause !== null &&
                "response" in cause
                    ? (cause as { response?: { status?: number } }).response
                          ?.status
                    : undefined;
            unauthorized = status === 401;
            denied = status === 403;
            unavailable = status !== 401 && status !== 403;
        } finally {
            if (requestGeneration === generation) loading = false;
        }
        if (requestGeneration === generation) void loadSelections();
    }

    async function loadSelections(notice = "") {
        selectionNotice = notice;
        const requestGeneration = ++selectionGeneration;
        selections = [];
        readinessByKey = new Map();
        selectionError = "";
        if (!deviceId || !userId || !applicationId) {
            selectionLoading = false;
            return;
        }
        selectionLoading = true;
        try {
            const api = localStorageUrl ? localSelectionsApi : selectionsApi;
            const response = await api.listSelections({
                deviceId,
                userId,
                applicationId,
            });
            if (requestGeneration === selectionGeneration) {
                selections = response.items;
                readinessByKey = indexSelectionReadiness(response.readiness);
            }
        } catch (cause) {
            if (requestGeneration !== selectionGeneration) return;
            const status =
                typeof cause === "object" &&
                cause !== null &&
                "response" in cause
                    ? (cause as { response?: { status?: number } }).response
                          ?.status
                    : undefined;
            selectionError =
                status === 401
                    ? "Storage rejected the Management token. Sign in again."
                    : status === 403
                      ? "Access denied. Your Management policy does not allow Storage Selection."
                      : "Cannot read Selections. Check the connection and select Refresh readiness.";
        } finally {
            if (requestGeneration === selectionGeneration)
                selectionLoading = false;
        }
    }

    function isSelected(item: StorageInventoryResponse["items"][number]) {
        return selections.some(
            (selection) =>
                selection.resourceKind === item.type &&
                selection.resourceId === item.id,
        );
    }

    async function updateSelection(
        item: StorageInventoryResponse["items"][number],
    ) {
        if (!deviceId || !userId || !applicationId) return;
        const deselect = isSelected(item);
        if (
            deselect &&
            !confirm(
                `Deselect ${item.name ?? "this Resource"}? This stops replication of this Resource to and from the selected Device when it learns of the change. It does not delete the Resource or revoke the Device.`,
            )
        ) {
            return;
        }
        selectionNotice = "";
        selectionBusyId = item.id;
        selectionError = "";
        try {
            if (deselect) {
                await selectionsApi.deleteSelection({
                    deviceId,
                    userId,
                    applicationId,
                    resourceKind: item.type,
                    resourceId: item.id,
                });
            } else {
                await selectionsApi.createSelection({
                    selection: {
                        deviceId,
                        userId,
                        applicationId,
                        resourceKind: item.type,
                        resourceId: item.id,
                    },
                });
            }
            await loadSelections(
                deselect
                    ? "Selection removed. This does not delete the Resource."
                    : "Selection saved. This does not grant Resource access or confirm Replica readiness.",
            );
        } catch {
            selectionError =
                "Selection update not confirmed. Select Refresh readiness before you retry.";
        } finally {
            selectionBusyId = "";
        }
    }

    async function changePage(nextOffset: number) {
        const requestGeneration = ++generation;
        selectionNotice = "";
        items = [];
        loading = true;
        offset = nextOffset;
        unauthorized = false;
        denied = false;
        unavailable = false;
        try {
            const response = await api.listStorageInventory({
                userId,
                applicationId,
                offset,
                limit: pageSize,
            });
            if (requestGeneration !== generation) return;
            items = response.items;
            hasMore = response.hasMore;
        } catch (cause) {
            if (requestGeneration !== generation) return;
            const status =
                typeof cause === "object" &&
                cause !== null &&
                "response" in cause
                    ? (cause as { response?: { status?: number } }).response
                          ?.status
                    : undefined;
            unauthorized = status === 401;
            denied = status === 403;
            unavailable = status !== 401 && status !== 403;
        } finally {
            if (requestGeneration === generation) loading = false;
        }
    }

    onMount(() => {
        void findLocalStorage().catch(() => {}).then(loadSelectors).catch(() => {
            unavailable = true;
            loading = false;
        });
    });
</script>

<Card
    title="Resource inventory"
    description="Choose a User and Application to browse Resources. Choose an approved Device to change its Selection. Selection does not grant access or confirm that a copy is ready."
>
    <div
        class="grid min-w-0 gap-4 [grid-template-columns:repeat(auto-fit,minmax(min(100%,12rem),1fr))]"
    >
        <FormField label="User">
            {#snippet children(control)}
                <Select
                    class="min-w-0 max-w-full"
                    aria-label="Storage User"
                    bind:value={userId}
                    onchange={loadInventory}
                    disabled={selectionBusyId !== ""}
                    {...control}
                >
                    <option value="">Select a User</option>
                    {#each users as user (user.sub)}
                        <option value={user.sub}>
                            {user.name ||
                                user.preferredUsername ||
                                user.email ||
                                "Unnamed User"} — {user.sub}
                        </option>
                    {/each}
                </Select>
            {/snippet}
        </FormField>
        <FormField label="Application">
            {#snippet children(control)}
                <Select
                    class="min-w-0 max-w-full"
                    aria-label="Storage Application"
                    bind:value={applicationId}
                    onchange={loadInventory}
                    disabled={selectionBusyId !== ""}
                    {...control}
                >
                    <option value="">Select an Application</option>
                    {#each applications as application (application.id)}
                        <option value={application.id}>
                            {application.name} — {application.id}
                        </option>
                    {/each}
                </Select>
            {/snippet}
        </FormField>
        <FormField label="Approved Device">
            {#snippet children(control)}
                <Select
                    class="min-w-0 max-w-full"
                    aria-label="Storage Device"
                    bind:value={deviceId}
                    onchange={() => void loadSelections()}
                    disabled={selectionBusyId !== ""}
                    {...control}
                >
                    <option value="">Select an approved Device</option>
                    {#each approvedDevices as device (device.id)}
                        <option value={device.id}>
                            {device.name} — {device.id}
                        </option>
                    {/each}
                </Select>
            {/snippet}
        </FormField>
    </div>
    {#if approvedDevices.length === 0 && !loading}
        <p role="status">No approved Devices are available for Selection.</p>
    {/if}
    {#if selectionError}
        <Alert tone="danger">{selectionError}</Alert>
    {/if}
    {#if selectionNotice}
        <Alert tone="success">{selectionNotice}</Alert>
    {:else if selectionBusyId}
        <Alert tone="info">Saving Selection…</Alert>
    {:else if selectionLoading}
        <Alert tone="info">Checking Selection and Replica readiness…</Alert>
    {/if}
    {#if loading}
        <p role="status">Loading Storage inventory…</p>
    {:else if unauthorized}
        <p role="alert">
            Storage rejected the sign-in token. Refresh the page and sign in
            again.
        </p>
    {:else if denied}
        <p role="alert">
            Access denied. Your Management policy does not have Storage
            inventory access.
        </p>
    {:else if unavailable}
        <p role="alert">
            Storage or a required service is unavailable. Try again later.
        </p>
    {:else if !userId || !applicationId}
        <p role="status">
            Select a User and Application to view registered Resources.
        </p>
    {:else if items.length === 0}
        <p role="status">
            No Resources are registered in Storage for this pair. Local-only
            data is not shown.
        </p>
    {:else if items.length > 0}
        <div class="overflow-x-auto">
            <table class="table">
                <thead>
                    <tr>
                        <th>Resource ID</th>
                        <th>Name</th>
                        <th>Type</th>
                        <th>Desired Selection</th>
                        <th>Replica readiness</th>
                        <th>Local Residency</th>
                    </tr>
                </thead>
                <tbody>
                    {#each items as item (`${item.type}:${item.id}`)}
                        <tr>
                            <td data-label="Resource ID">{item.id}</td>
                            <td data-label="Name">{item.name ?? "Unnamed"}</td>
                            <td data-label="Type">{typeLabels[item.type]}</td>
                            <td data-label="Desired Selection">
                                {#if !deviceId}
                                    Select a Device
                                {:else if selectionLoading}
                                    Loading…
                                {:else if selectionError}
                                    Unavailable
                                {:else}
                                    <div class="flex flex-col gap-2">
                                        <span>
                                            {isSelected(item)
                                                ? "Selected"
                                                : "Not selected"}
                                        </span>
                                        <Button
                                            variant="secondary"
                                            size="sm"
                                            type="button"
                                            disabled={selectionBusyId !== ""}
                                            onclick={() =>
                                                updateSelection(item)}
                                        >
                                            {selectionBusyId === item.id
                                                ? "Saving…"
                                                : isSelected(item)
                                                  ? "Deselect Resource"
                                                  : "Select for Device"}
                                        </Button>
                                    </div>
                                {/if}
                            </td>
                            <td data-label="Replica readiness">
                                {#if !deviceId}
                                    Select a Device
                                {:else if selectionLoading}
                                    Loading…
                                {:else if selectionError}
                                    Unknown
                                {:else if isSelected(item)}
                                    {@const display = formatReplicaReadiness(
                                        readinessByKey.get(
                                            selectionReadinessKey(
                                                item.type,
                                                item.id,
                                            ),
                                        ),
                                    )}
                                    <div class="flex flex-col gap-0.5">
                                        <span>{display.label}</span>
                                        <span class="text-xs opacity-75">
                                            {display.detail}
                                        </span>
                                    </div>
                                {:else}
                                    Not selected
                                {/if}
                            </td>
                            <td data-label="Local Residency">
                                {#if item.type === ResourceKind.Filesystem}
                                    <details>
                                        <summary>
                                            Manage this Node's Residency
                                        </summary>
                                        <ResourceResidency
                                            filesystemId={item.id}
                                            storageUrl={localStorageUrl}
                                            onApplied={() => void loadSelections()}
                                        />
                                    </details>
                                {:else}
                                    Not applicable
                                {/if}
                            </td>
                        </tr>
                    {/each}
                </tbody>
            </table>
        </div>
        <div class="mt-3 flex flex-wrap items-center gap-2">
            <Button
                variant="secondary"
                size="sm"
                type="button"
                disabled={offset === 0 || loading || selectionBusyId !== ""}
                onclick={() => void changePage(Math.max(0, offset - pageSize))}
            >
                Previous
            </Button>
            <span>Items {offset + 1}–{offset + items.length}</span>
            <Button
                variant="secondary"
                size="sm"
                type="button"
                disabled={!deviceId || selectionLoading || selectionBusyId !== ""}
                onclick={() => void loadSelections()}
            >
                Refresh readiness
            </Button>
            <Button
                variant="secondary"
                size="sm"
                type="button"
                disabled={!hasMore || loading || selectionBusyId !== ""}
                onclick={() => void changePage(offset + pageSize)}
            >
                Next
            </Button>
        </div>
    {/if}
</Card>
