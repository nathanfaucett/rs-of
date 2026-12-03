<script lang="ts">
    import {
        ClientProfile,
        type ClientRegistration,
        ClientType,
        GrantType,
        ResponseType,
        TokenEndpointAuthMethod,
    } from "@ofsdk/idp-client";
    import { onMount } from "svelte";
    import { goto } from "$app/navigation";
    import { resolve } from "$app/paths";
    import { page } from "$app/state";
    import Modal from "$lib/common/components/Modal.svelte";
    import StorageInventory from "$lib/common/components/StorageInventory.svelte";
    import {
        type CreatedClient,
        createdClients,
    } from "$lib/common/state/createdClients.svelte";
    import {
        type Application,
        idpAdministration,
    } from "$lib/common/state/idpAdministration";
    import { idpApi } from "$lib/common/state/idpClient.svelte";
    import { managementPolicyError } from "$lib/common/state/managementPolicyError";
    import { notifications } from "$lib/common/state/notifications.svelte";
    import { Alert, Card, Field, Page, PageHeader } from "$lib/ui";

    import ApplicationPolicy from "./ApplicationPolicy.svelte";

    const applicationId = page.params.applicationId ?? "";
    if (!applicationId) throw new Error("Application ID is required");

    const profileOptions = Object.values(ClientProfile);

    const defaultAllowedGrantTypes = [
        GrantType.AuthorizationCode,
        GrantType.RefreshToken,
    ];
    const defaultResponseTypes = [ResponseType.Code];

    let loading = $state(false);
    let saving = $state(false);
    let deleting = $state(false);
    let error = $state<string | null>(null);
    let application = $state<Application | null>(null);

    let appName = $state("");
    let appDescription = $state("");
    let editApplicationModalRef: Modal;

    let creatingClient = $state(false);
    let createClientModalRef: Modal;

    let clientName = $state("");
    let clientUri = $state("");
    let redirectUrisText = $state("");
    let allowedScopesText = $state("");
    let profile = $state(ClientProfile.WebApplication);

    let persistedClients = $state.raw<CreatedClient[]>([]);
    let clientsLoading = $state(true);
    let clientsError = $state<string | null>(null);
    const applicationClients = $derived.by(() => {
        const clients = new Map<string, CreatedClient>();
        for (const client of persistedClients) {
            clients.set(client.clientId, client);
        }
        for (const client of createdClients.forApplication(applicationId)) {
            if (!clients.has(client.clientId)) {
                clients.set(client.clientId, client);
            }
        }
        return [...clients.values()];
    });

    let readableClientIds = $state.raw(new Set<string>());

    async function loadClients(generation = createdClients.generation) {
        clientsLoading = true;
        clientsError = null;
        try {
            const result: ClientRegistration[] = [];
            for (let offset = 0; ; offset += 100) {
                const page = await idpApi.listApplicationClients({
                    applicationId,
                    offset,
                    limit: 100,
                });
                if (generation !== createdClients.generation) return;
                result.push(...page);
                if (page.length < 100) break;
            }
            persistedClients = result.flatMap(
                ({ clientId, clientName, profile, tokenEndpointAuthMethod }) =>
                    clientId
                        ? [
                              {
                                  applicationId,
                                  clientId,
                                  clientName,
                                  profile,
                                  tokenEndpointAuthMethod,
                              },
                          ]
                        : [],
            );
            readableClientIds = new Set(
                persistedClients.map((client) => client.clientId),
            );
        } catch (cause) {
            if (generation !== createdClients.generation) return;
            console.error(cause);
            clientsError = managementPolicyError(cause, "list clients");
        } finally {
            if (generation === createdClients.generation) {
                clientsLoading = false;
            }
        }
    }

    async function checkClientRead(clientId: string, generation: number) {
        try {
            await idpApi.getRegister({ clientId });
            if (generation === createdClients.generation) {
                readableClientIds = new Set([...readableClientIds, clientId]);
            }
        } catch {
            // Creating a Client does not grant permission to read it.
        }
    }

    async function copyClientId(clientId: string) {
        try {
            await navigator.clipboard.writeText(clientId);
            notifications.add("Client ID copied", "success");
        } catch {
            notifications.add(
                "Could not copy. Select and copy the ID.",
                "error",
            );
        }
    }

    function parseLines(value: string): string[] {
        return value
            .split("\n")
            .map((entry) => entry.trim())
            .filter(Boolean);
    }

    function parseTokens(value: string): string[] {
        return value
            .split(/[\s,]+/)
            .map((entry) => entry.trim())
            .filter(Boolean);
    }

    function resetClientForm() {
        clientName = "";
        clientUri = "";
        redirectUrisText = "";
        allowedScopesText = "";
        profile = ClientProfile.WebApplication;
    }

    async function loadApplication() {
        loading = true;
        error = null;

        try {
            application = await idpAdministration.getApplication({
                applicationId,
            });
            appName = application.name;
            appDescription = application.description ?? "";
        } catch (cause) {
            console.error(cause);
            error =
                cause instanceof Error
                    ? cause.message
                    : "Failed to load application";
            notifications.add("Failed to load application", "error");
        } finally {
            loading = false;
        }
    }

    function openEditApplication() {
        if (!application) return;
        appName = application.name;
        appDescription = application.description ?? "";
        editApplicationModalRef.show();
    }

    async function onSaveApplication(event: SubmitEvent) {
        event.preventDefault();
        if (!application) return;

        saving = true;
        try {
            application = await idpAdministration.updateApplication({
                applicationId,
                applicationRegistration: {
                    name: appName.trim() || undefined,
                    uri: application.uri,
                    description: appDescription.trim() || undefined,
                },
            });
            notifications.add("Application saved", "success");
            appName = application.name;
            appDescription = application.description ?? "";
            editApplicationModalRef.close();
        } catch (cause) {
            console.error(cause);
            notifications.add("Failed to save application", "error");
        } finally {
            saving = false;
        }
    }

    async function onDeleteApplication() {
        if (!confirm("Delete this application?")) {
            return;
        }

        deleting = true;
        try {
            await idpApi.deleteApplication({ applicationId });
            notifications.add("Application deleted", "success");
            await goto(resolve("/applications"));
        } catch (cause) {
            console.error(cause);
            notifications.add("Failed to delete application", "error");
        } finally {
            deleting = false;
        }
    }

    async function onCreateClient(event: SubmitEvent) {
        event.preventDefault();

        if (!application || creatingClient) {
            return;
        }

        if (!clientName.trim()) {
            notifications.add("Client name is required", "error");
            return;
        }

        creatingClient = true;
        const generation = createdClients.generation;
        try {
            const created = await idpApi.register({
                clientRegistration: {
                    application: { uri: application.uri },
                    clientName: clientName.trim(),
                    profile,
                    clientType: ClientType.Public,
                    tokenEndpointAuthMethod: TokenEndpointAuthMethod.None,
                    allowedGrantTypes: defaultAllowedGrantTypes,
                    responseTypes: defaultResponseTypes,
                    redirectUris: parseLines(redirectUrisText),
                    allowedScopes: parseTokens(allowedScopesText),
                    clientUri: clientUri.trim() || undefined,
                },
            });
            if (generation !== createdClients.generation) return;
            createdClients.add(applicationId, created);
            resetClientForm();
            createClientModalRef.close();
            notifications.add("Client created", "success");
            await loadClients(generation);
            if (created.clientId)
                void checkClientRead(created.clientId, generation);
        } catch (cause) {
            if (generation !== createdClients.generation) return;
            console.error(cause);
            notifications.add("Failed to create client", "error");
        } finally {
            creatingClient = false;
        }
    }

    $effect(() => {
        const generation = createdClients.generation;
        persistedClients = [];
        readableClientIds = new Set();
        void loadClients(generation);
    });

    onMount(() => {
        void loadApplication();
    });
</script>

<svelte:head>
    <title
        >{(application?.id === page.params.applicationId &&
            application?.name) ||
            page.params.applicationId} — Application — of</title
    >
</svelte:head>

<Page>
    <PageHeader title="Application Detail" />

    {#if error}
        <Alert tone="danger">{error}</Alert>
    {:else if loading}
        <Card tone="subtle">Loading application...</Card>
    {:else if application}
        {#snippet applicationActions()}
            <div class="flex flex-wrap gap-2">
                <button
                    class="btn btn-secondary btn-sm"
                    type="button"
                    onclick={openEditApplication}
                    disabled={saving || deleting}
                >
                    Edit
                </button>
                <button
                    class="btn btn-danger btn-sm"
                    type="button"
                    onclick={onDeleteApplication}
                    disabled={saving || deleting}
                >
                    {deleting ? "Deleting..." : "Delete"}
                </button>
            </div>
        {/snippet}
        <Card
            title="Application"
            description="ID: {application.id}"
            actions={applicationActions}
        >
            <div class="flex flex-col gap-2">
                <p class="mb-0"><strong>Name:</strong> {application.name}</p>
                <p class="mb-0 break-all">
                    <strong>URI:</strong>
                    {application.uri}
                </p>
                <p class="mb-0">
                    <strong>Description:</strong>
                    {application.description ?? "-"}
                </p>
            </div>
        </Card>

        <StorageInventory initialApplicationId={application.id} />

        {#key application.id}
            <ApplicationPolicy applicationId={application.id} />
        {/key}

        {#snippet clientActions()}
            <button
                class="btn btn-primary btn-sm"
                type="button"
                onclick={() => createClientModalRef.show()}
            >
                Add client
            </button>
        {/snippet}
        <Card
            title="Clients"
            description="Registered OAuth Clients for this application."
            actions={clientActions}
        >
            {#if clientsError}
                <Alert tone="danger">{clientsError}</Alert>
                <button
                    class="btn btn-secondary btn-md"
                    type="button"
                    onclick={() => loadClients()}
                    disabled={clientsLoading}
                >
                    Retry
                </button>
            {/if}
            {#if clientsLoading && applicationClients.length === 0}
                <Card tone="subtle">Loading clients...</Card>
            {:else if applicationClients.length === 0 && !clientsError}
                <Card tone="subtle">No clients found.</Card>
            {:else if applicationClients.length > 0}
                <div
                    class="overflow-x-auto rounded-card border border-line bg-surface"
                >
                    <table class="table">
                        <thead>
                            <tr>
                                <th>Client ID</th>
                                <th>Name</th>
                                <th>Profile</th>
                                <th>Auth Method</th>
                            </tr>
                        </thead>
                        <tbody>
                            {#each applicationClients as client (client.clientId)}
                                <tr>
                                    <td data-label="Client ID">
                                        {#if readableClientIds.has(client.clientId)}
                                            <a
                                                href={resolve(
                                                    `/clients/${encodeURIComponent(client.clientId)}?application=${applicationId}`,
                                                )}
                                            >
                                                {client.clientId}
                                            </a>
                                        {:else}
                                            <span>{client.clientId}</span>
                                        {/if}
                                        <button
                                            class="btn btn-secondary btn-sm"
                                            type="button"
                                            onclick={() =>
                                                copyClientId(client.clientId)}
                                        >
                                            Copy ID
                                        </button>
                                    </td>
                                    <td data-label="Name">
                                        {client.clientName}
                                    </td>
                                    <td data-label="Profile">
                                        {client.profile}
                                    </td>
                                    <td data-label="Auth Method">
                                        {client.tokenEndpointAuthMethod}
                                    </td>
                                </tr>
                            {/each}
                        </tbody>
                    </table>
                </div>
            {/if}
        </Card>
    {/if}

    <Modal bind:this={editApplicationModalRef} title="Edit Application">
        <form class="flex flex-col gap-4" onsubmit={onSaveApplication}>
            <Field label="Name">
                {#snippet children(control)}
                    <input bind:value={appName} type="text" {...control} />
                {/snippet}
            </Field>
            <Field
                label="URI"
                description="The URI cannot change after creation."
            >
                {#snippet children(control)}
                    <input
                        value={application?.uri ?? ""}
                        readonly
                        type="text"
                        {...control}
                    />
                {/snippet}
            </Field>
            <Field label="Description">
                {#snippet children(control)}
                    <textarea bind:value={appDescription} rows="3" {...control}
                    ></textarea>
                {/snippet}
            </Field>
            <div class="flex justify-end gap-2">
                <button
                    class="btn btn-secondary btn-md"
                    type="button"
                    onclick={() => editApplicationModalRef.close()}
                    disabled={saving}
                >
                    Cancel
                </button>
                <button
                    class="btn btn-primary btn-md"
                    type="submit"
                    disabled={saving || deleting}
                >
                    {saving ? "Saving..." : "Save"}
                </button>
            </div>
        </form>
    </Modal>

    <Modal bind:this={createClientModalRef} title="Create Client">
        <form class="flex flex-col gap-4" onsubmit={onCreateClient}>
            <Field label="Client name" required>
                {#snippet children(control)}
                    <input bind:value={clientName} type="text" {...control} />
                {/snippet}
            </Field>
            <Field label="Client URI">
                {#snippet children(control)}
                    <input bind:value={clientUri} type="url" {...control} />
                {/snippet}
            </Field>
            <Field label="Redirect URIs">
                {#snippet children(control)}
                    <textarea
                        bind:value={redirectUrisText}
                        rows="3"
                        {...control}></textarea>
                {/snippet}
            </Field>
            <Field label="Allowed scopes">
                {#snippet children(control)}
                    <textarea
                        bind:value={allowedScopesText}
                        rows="2"
                        {...control}></textarea>
                {/snippet}
            </Field>
            <Field label="Profile">
                {#snippet children(control)}
                    <select bind:value={profile} {...control}>
                        {#each profileOptions as option (option)}
                            <option value={option}>{option}</option>
                        {/each}
                    </select>
                {/snippet}
            </Field>
            <div class="flex justify-end gap-2">
                <button
                    class="btn btn-secondary btn-md"
                    type="button"
                    onclick={() => createClientModalRef.close()}
                    disabled={creatingClient}
                >
                    Cancel
                </button>
                <button
                    class="btn btn-primary btn-md"
                    type="submit"
                    disabled={creatingClient}
                >
                    {creatingClient ? "Creating..." : "Create client"}
                </button>
            </div>
        </form>
    </Modal>
</Page>
