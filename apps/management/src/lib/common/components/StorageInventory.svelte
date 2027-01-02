<script lang="ts">
    import {
        Configuration,
        ResourceKind,
        ResourcesApi,
        type StorageInventoryResponse,
    } from "@ofsdk/storage-client/generated";
    import { Button, Card, FormField, Select } from "@ofsdk/ui";

    import { invoke } from "@tauri-apps/api/core";
    import { onMount } from "svelte";
    import {
        readAllApplications,
        readAllUsers,
    } from "$lib/common/state/directory";
    import type { Application } from "$lib/common/state/idpAdministration";
    import {
        getIdpApiUrl,
        ownerAccessToken,
    } from "$lib/common/state/idpClient.svelte";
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
    let userId = $state("");
    let applicationId = $state("");
    let items = $state.raw<StorageInventoryResponse["items"]>([]);
    let offset = $state(0);
    let hasMore = $state(false);
    let loading = $state(false);
    let unauthorized = $state(false);
    let denied = $state(false);
    let unavailable = $state(false);

    let localStorageUrl = $state<string>();
    let generation = 0;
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
        const [foundUsers, foundApplications] = await Promise.all([
            readAllUsers(),
            readAllApplications(),
        ]);
        users = foundUsers;
        applications = foundApplications;
        userId = "";
        applicationId = "";
        await loadInventory();
    }

    async function loadInventory() {
        if (userId && applicationId) return changePage(0);
        generation += 1;
        items = [];
        hasMore = false;
        unauthorized = false;
        denied = false;
        unavailable = false;
        offset = 0;
        loading = false;
    }

    async function changePage(nextOffset: number) {
        const requestGeneration = ++generation;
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
    description="Choose a User and Application to browse Resources."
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
    </div>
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
                        <th>Local Residency</th>
                    </tr>
                </thead>
                <tbody>
                    {#each items as item (`${item.type}:${item.id}`)}
                        <tr>
                            <td data-label="Resource ID">{item.id}</td>
                            <td data-label="Name">{item.name ?? "Unnamed"}</td>
                            <td data-label="Type">{typeLabels[item.type]}</td>
                            <td data-label="Local Residency">
                                {#if item.type === ResourceKind.Filesystem}
                                    <details>
                                        <summary>
                                            Manage this Node's Residency
                                        </summary>
                                        <ResourceResidency
                                            filesystemId={item.id}
                                            storageUrl={localStorageUrl}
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
                disabled={offset === 0 || loading}
                onclick={() => void changePage(Math.max(0, offset - pageSize))}
            >
                Previous
            </Button>
            <span>Items {offset + 1}–{offset + items.length}</span>
            <Button
                variant="secondary"
                size="sm"
                type="button"
                disabled={!hasMore || loading}
                onclick={() => void changePage(offset + pageSize)}
            >
                Next
            </Button>
        </div>
    {/if}
</Card>
