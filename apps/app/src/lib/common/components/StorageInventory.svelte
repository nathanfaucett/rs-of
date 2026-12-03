<script lang="ts">
    import {
        Configuration,
        ResourcesApi,
        type StorageInventoryResponse,
    } from "@ofsdk/storage-client/generated";
    import { onMount } from "svelte";
    import {
        type Application,
        idpAdministration,
    } from "$lib/common/state/idpAdministration";
    import {
        idpApi,
        ownerAccessToken,
    } from "$lib/common/state/idpClient.svelte";
    import { managementApi } from "$lib/common/state/managementClient.svelte";
    import { getStorageApiUrl } from "$lib/common/state/storageApiUrl.svelte";
    import { Card, Field } from "$lib/ui";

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
    let upgrading = $state(false);
    let upgradeFailed = $state(false);
    let generation = 0;
    const pageSize = 50;

    const api = new ResourcesApi(
        new Configuration({
            get basePath() {
                return getStorageApiUrl() ?? undefined;
            },
            accessToken: () => ownerAccessToken("idp-management"),
        }),
    );

    async function loadSelectors() {
        loading = true;
        const [foundUsers, foundApplications] = await Promise.all([
            (async () => {
                const result: typeof users = [];
                for (let offset = 0; ; offset += 100) {
                    const page = await idpApi.listUsers({ offset, limit: 100 });
                    result.push(
                        ...page.map(
                            ({ sub, name, preferredUsername, email }) => ({
                                sub,
                                name: name ?? null,
                                preferredUsername: preferredUsername ?? null,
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
        ]);
        users = foundUsers;
        applications = foundApplications;
        userId = "";
        applicationId = "";
        await loadInventory();
    }

    async function loadInventory() {
        const requestGeneration = ++generation;
        items = [];
        hasMore = false;
        unauthorized = false;
        denied = false;
        unavailable = false;
        offset = 0;
        if (!userId || !applicationId) {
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
    }

    async function upgradeStorageAccess() {
        upgrading = true;
        upgradeFailed = false;
        try {
            await managementApi.upgradeStorageCatalogPermission({});
            await loadInventory();
        } catch {
            upgradeFailed = true;
        } finally {
            upgrading = false;
        }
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
        void loadSelectors().catch(() => {
            unavailable = true;
            loading = false;
        });
    });
</script>

<Card
    title="Storage"
    description="Resource metadata for one User and Application. This does not grant access to Resource contents."
>
    <div class="flex flex-wrap gap-4">
        <Field label="User">
            {#snippet children(control)}
                <select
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
                </select>
            {/snippet}
        </Field>
        <Field label="Application">
            {#snippet children(control)}
                <select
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
                </select>
            {/snippet}
        </Field>
    </div>

    {#if loading}
        <p role="status">Loading Storage inventory…</p>
    {:else if unauthorized}
        <p role="alert">
            Storage rejected the sign-in token. Refresh the page and sign in
            again.
        </p>
    {:else if denied}
        <div role="alert">
            <p>
                Access denied. Your Management policy does not have Storage
                inventory access.
            </p>
            <button
                class="btn btn-secondary btn-sm mt-2"
                type="button"
                disabled={upgrading}
                onclick={() => void upgradeStorageAccess()}
            >
                {upgrading ? "Upgrading policy…" : "Upgrade Management policy"}
            </button>
            {#if upgradeFailed}
                <p>Policy upgrade failed. Check your Management permissions.</p>
            {/if}
        </div>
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
                    <tr><th>Resource ID</th><th>Name</th><th>Type</th></tr>
                </thead>
                <tbody>
                    {#each items as item (`${item.type}:${item.id}`)}
                        <tr>
                            <td>{item.id}</td><td>
                                {item.name ?? "Unnamed"}
                            </td><td>
                                {item.capabilities
                                    .map((capability) =>
                                        capability === "sql"
                                            ? "SQL"
                                            : capability === "kv"
                                              ? "KV"
                                              : "Filesystem",
                                    )
                                    .join(", ")}
                                {#if item.kvStatus}
                                    <span class="block text-sm opacity-70">
                                        {item.kvStatus === "enabled"
                                            ? "KV enabled"
                                            : item.kvStatus === "not_enabled"
                                              ? "KV not enabled"
                                              : "KV status unknown"}
                                    </span>
                                {/if}
                            </td>
                        </tr>
                    {/each}
                </tbody>
            </table>
        </div>
        <div class="mt-3 flex items-center gap-2">
            <button
                class="btn btn-secondary btn-sm"
                type="button"
                disabled={offset === 0 || loading}
                onclick={() => void changePage(Math.max(0, offset - pageSize))}
            >
                Previous
            </button>
            <span>Items {offset + 1}–{offset + items.length}</span>
            <button
                class="btn btn-secondary btn-sm"
                type="button"
                disabled={!hasMore || loading}
                onclick={() => void changePage(offset + pageSize)}
            >
                Next
            </button>
        </div>
    {/if}
</Card>
