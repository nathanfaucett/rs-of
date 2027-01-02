<script lang="ts">
    import {
        Alert,
        Button,
        Card,
        ConfirmDialog,
        Dialog,
        FormField,
        Input,
        Page,
        PageHeader,
    } from "@ofsdk/ui";
    import { onMount } from "svelte";
    import ListDiscovery from "$lib/common/components/ListDiscovery.svelte";
    import SyncRuleFields from "$lib/common/components/SyncRuleFields.svelte";
    import {
        confirmDevice,
        type Device,
        type DeviceInvitation,
        deviceError,
        inviteDevice,
        isLimited,
        listDevices,
        removeDevice,
        renameDevice,
        type SyncRule,
        setDeviceRule,
    } from "$lib/common/state/devices.svelte";
    import {
        discoverRows,
        type ListOrder,
    } from "$lib/common/state/listDiscovery";
    import { managementPolicyError } from "$lib/common/state/managementPolicyError";
    import { notifications } from "$lib/common/state/notifications.svelte";

    const everything: SyncRule = { applications: [], users: [] };

    let devices = $state.raw<Device[]>([]);
    let invitations = $state.raw<DeviceInvitation[]>([]);
    /** The code of the last invitation. The service shows it once. */
    let invitation = $state.raw<{ id: string; code: string }>();
    let loaded = $state(false);
    let error = $state("");
    let busy = $state(false);
    let formError = $state("");
    let search = $state("");
    let order = $state<ListOrder>("default");

    let reviewed = $state.raw<DeviceInvitation>();
    let reviewOpen = $state(false);
    let edited = $state.raw<Device>();
    let renameOpen = $state(false);
    let name = $state("");
    let ruleOpen = $state(false);
    let removeOpen = $state(false);
    let rule = $state.raw<SyncRule>(everything);
    let limited = $state(false);

    const visibleRows = $derived(
        discoverRows(devices, search, order, (row) => [row.id, row.publicKey]),
    );

    async function load() {
        try {
            const list = await listDevices();
            devices = list.devices;
            invitations = list.invitations;
            if (invitation && !invitations.some(({ id }) => id === invitation?.id))
                invitation = undefined;
            error = "";
            loaded = true;
        } catch (cause) {
            error = managementPolicyError(cause, "read the devices");
        }
    }

    /** Runs one change, then reads the list again. Returns whether the change succeeded. */
    async function change(
        action: string,
        done: string,
        apply: () => Promise<unknown>,
    ): Promise<boolean> {
        if (busy) return false;
        busy = true;
        formError = "";
        try {
            await apply();
            notifications.add(done, "success");
            return true;
        } catch (cause) {
            formError = await deviceError(cause, action);
            return false;
        } finally {
            await load();
            busy = false;
        }
    }

    async function invite() {
        const invited = await change(
            "create an invitation",
            "Invitation created",
            async () => {
                const response = await inviteDevice();
                invitation = { id: response.id, code: response.invitation };
            },
        );
        if (!invited) notifications.add(formError, "error");
    }

    async function copyInvitation(code: string) {
        try {
            await navigator.clipboard.writeText(code);
            notifications.add("Invitation copied", "success");
        } catch {
            notifications.add("Copy the invitation by hand", "error");
        }
    }

    async function withdraw(open: DeviceInvitation) {
        const rejected = open.request !== undefined;
        const withdrawn = await change(
            rejected ? "reject the device" : "cancel the invitation",
            rejected ? "Pairing rejected" : "Pairing canceled",
            () => removeDevice(open.id),
        );
        if (withdrawn) reviewOpen = false;
        else notifications.add(formError, "error");
    }

    function review(open: DeviceInvitation) {
        reviewed = open;
        rule = everything;
        limited = false;
        formError = "";
        reviewOpen = true;
    }

    function edit(device: Device) {
        edited = device;
        name = device.name;
        rule = device.rule;
        limited = isLimited(device.rule);
        formError = "";
    }

    /** Returns the rule to store, or nothing if the person did not finish it. */
    function chosenRule(): SyncRule | undefined {
        if (!limited) return everything;
        if (isLimited(rule)) return rule;
        formError = "Choose at least one Application or User.";
        return undefined;
    }

    async function onConfirm(event: SubmitEvent) {
        event.preventDefault();
        const request = reviewed?.request;
        const chosen = chosenRule();
        if (!reviewed || !request || !chosen) return;
        const { id } = reviewed;
        if (
            await change("confirm the device", "Pairing complete", () =>
                confirmDevice(id, request.publicKey, chosen),
            )
        )
            reviewOpen = false;
    }

    async function onRename(event: SubmitEvent) {
        event.preventDefault();
        const device = edited;
        const next = name.trim();
        if (!device) return;
        if (!next || new TextEncoder().encode(next).length > 512) {
            formError = "Device name must be 1 to 512 bytes after trimming.";
            return;
        }
        if (
            await change("rename the device", "Device renamed", () =>
                renameDevice(device.id, next),
            )
        )
            renameOpen = false;
    }

    async function onSetRule(event: SubmitEvent) {
        event.preventDefault();
        const device = edited;
        const chosen = chosenRule();
        if (!device || !chosen) return;
        if (
            await change("change what the device gets", "Device rule saved", () =>
                setDeviceRule(device.id, chosen),
            )
        )
            ruleOpen = false;
    }

    async function onRemove() {
        const device = edited;
        if (!device) return;
        if (
            await change("remove the device", "Device removed", () =>
                removeDevice(device.id),
            )
        )
            removeOpen = false;
        else notifications.add(formError, "error");
    }

    function ruleSummary({ applications, users }: SyncRule): string {
        const parts = [
            applications.length && `Applications: ${applications.length}`,
            users.length && `Users: ${users.length}`,
        ].filter(Boolean);
        return parts.length ? `Limited (${parts.join(", ")})` : "Everything";
    }

    onMount(() => {
        void load();
        const timer = setInterval(() => {
            if (!busy) void load();
        }, 3000);
        return () => clearInterval(timer);
    });
</script>

{#snippet publicKey(key: string)}
    <code class="text-xs break-all">{key}</code>
{/snippet}

{#snippet actions(close: () => void, submit: string)}
    {#if formError}<Alert tone="danger">{formError}</Alert>{/if}
    <div class="flex flex-wrap justify-end gap-2">
        <Button
            variant="secondary"
            size="md"
            type="button"
            disabled={busy}
            onclick={close}
        >
            Cancel
        </Button>
        <Button variant="default" size="md" type="submit" disabled={busy}>
            {submit}
        </Button>
    </div>
{/snippet}

<Page>
    <PageHeader
        title="Devices"
        description="The Nodes that sync this Installation."
    >
        {#snippet actions()}
            <Button
                variant="default"
                size="md"
                type="button"
                disabled={busy}
                onclick={() => void invite()}
            >
                Add a device
            </Button>
        {/snippet}
    </PageHeader>

    {#if error}<Alert tone="danger">{error}</Alert>{/if}
    {#if !loaded && !error}
        <Card tone="subtle">Loading devices...</Card>
    {/if}

    {#each invitations as open (open.id)}
        <Card title={open.request ? "Confirm device" : "Add a device"}>
            <div class="flex flex-col gap-3">
                {#if open.request}
                    <p class="mb-0">
                        <strong>{open.request.name}</strong> wants to join. Compare
                        its key with the key that it shows.
                    </p>
                    {@render publicKey(open.request.publicKey)}
                {:else if invitation?.id === open.id}
                    <p class="mb-0">
                        On your other device, run this command. It shows a key
                        and waits. Then confirm that key here.
                    </p>
                    <pre
                        class="rounded-lg border border-border p-3 text-xs break-all whitespace-pre-wrap">data-node join DIRECTORY {invitation.code} NAME</pre>
                {:else}
                    <p class="mb-0">
                        Waiting for the other device. The invitation is shown
                        only once.
                    </p>
                {/if}
                <p class="mb-0 text-sm text-muted-foreground">
                    Expires at {new Date(
                        open.expiresAt * 1000,
                    ).toLocaleTimeString()}. Use it once.
                </p>
                <div class="flex flex-wrap gap-2">
                    {#if open.request}
                        <Button
                            variant="default"
                            size="md"
                            type="button"
                            disabled={busy}
                            onclick={() => review(open)}
                        >
                            Confirm device
                        </Button>
                    {:else if invitation?.id === open.id}
                        <Button
                            variant="secondary"
                            size="md"
                            type="button"
                            onclick={() =>
                                void copyInvitation(invitation?.code ?? "")}
                        >
                            Copy invitation
                        </Button>
                    {/if}
                    <Button
                        variant="secondary"
                        size="md"
                        type="button"
                        disabled={busy}
                        onclick={() => void withdraw(open)}
                    >
                        {open.request ? "Reject" : "Cancel"}
                    </Button>
                </div>
            </div>
        </Card>
    {/each}

    <ListDiscovery
        listScope="loaded devices"
        fields="Name, ID, or public key."
        bind:search
        bind:order
    />

    {#each devices as device (device.id)}
        {#if device.holdsDataOutsideRule}
            <Alert tone="warning">
                <strong>{device.name}</strong> still holds data outside its rule.
                It deletes the data when another device confirms that it holds a
                copy. If this message stays, let the device get the data again
                until it syncs, then set the rule again.
            </Alert>
        {/if}
    {/each}

    {#if loaded && visibleRows.length === 0}
        <Card tone="subtle">
            <p class="mb-0" role="status">No matching devices.</p>
        </Card>
    {:else if loaded}
        <div class="overflow-x-auto rounded-xl border border-border bg-card">
            <table class="table">
                <thead>
                    <tr>
                        <th>Name</th>
                        <th>Gets</th>
                        <th>Public key</th>
                        <th>Actions</th>
                    </tr>
                </thead>
                <tbody>
                    {#each visibleRows as device (device.id)}
                        <tr>
                            <td data-label="Name">
                                {device.name}
                                {#if device.servicesNode}
                                    <span
                                        class="block text-xs text-muted-foreground"
                                    >
                                        The services use this device
                                    </span>
                                {/if}
                            </td>
                            <td data-label="Gets">
                                {ruleSummary(device.rule)}
                                {#if device.holdsDataOutsideRule === undefined}
                                    <span
                                        class="block text-xs text-muted-foreground"
                                    >
                                        Not confirmed by the device yet
                                    </span>
                                {/if}
                                {#if !device.servicesNode && device.hasCurrentAccounts !== undefined}
                                    <span
                                        class="block text-xs text-muted-foreground"
                                    >
                                        {device.hasCurrentAccounts
                                            ? "Accounts and keys are up to date"
                                            : "Accounts and keys are not up to date"}
                                    </span>
                                {/if}
                            </td>
                            <td data-label="Public key">
                                {@render publicKey(device.publicKey)}
                            </td>
                            <td data-label="Actions">
                                <div class="flex flex-wrap gap-2">
                                    <Button
                                        variant="secondary"
                                        size="md"
                                        type="button"
                                        disabled={busy}
                                        onclick={() => {
                                            edit(device);
                                            renameOpen = true;
                                        }}
                                    >
                                        Rename
                                    </Button>
                                    {#if !device.servicesNode}
                                        <Button
                                            variant="secondary"
                                            size="md"
                                            type="button"
                                            disabled={busy}
                                            onclick={() => {
                                                edit(device);
                                                ruleOpen = true;
                                            }}
                                        >
                                            Set rule
                                        </Button>
                                        <Button
                                            variant="destructive"
                                            size="md"
                                            type="button"
                                            disabled={busy}
                                            onclick={() => {
                                                edit(device);
                                                removeOpen = true;
                                            }}
                                        >
                                            Remove device
                                        </Button>
                                    {/if}
                                </div>
                            </td>
                        </tr>
                    {/each}
                </tbody>
            </table>
        </div>
    {/if}

    <Dialog bind:open={reviewOpen} title="Confirm device">
        {#if reviewOpen && reviewed?.request}
            <form class="flex flex-col gap-4" onsubmit={onConfirm}>
                <p class="mb-0">
                    Compare keys on both devices. Confirm
                    <strong>{reviewed.request.name}</strong> only if they are the
                    same.
                </p>
                {@render publicKey(reviewed.request.publicKey)}
                <SyncRuleFields bind:rule bind:limited disabled={busy} />
                {@render actions(() => {
                    reviewOpen = false;
                }, "Confirm device")}
            </form>
        {/if}
    </Dialog>

    <Dialog bind:open={renameOpen} title="Rename device">
        {#if renameOpen}
            <form class="flex flex-col gap-4" onsubmit={onRename}>
                <FormField label="Device name" required>
                    {#snippet children(control)}
                        <Input
                            {...control}
                            bind:value={name}
                            type="text"
                            disabled={busy}
                        />
                    {/snippet}
                </FormField>
                {@render actions(() => {
                    renameOpen = false;
                }, "Save")}
            </form>
        {/if}
    </Dialog>

    <Dialog bind:open={ruleOpen} title="Set rule">
        {#if ruleOpen && edited}
            <form class="flex flex-col gap-4" onsubmit={onSetRule}>
                <p class="mb-0">
                    <strong>{edited.name}</strong> deletes data that its new rule
                    does not include, after another device confirms that it holds
                    a copy.
                </p>
                <SyncRuleFields bind:rule bind:limited disabled={busy} />
                {@render actions(() => {
                    ruleOpen = false;
                }, "Save")}
            </form>
        {/if}
    </Dialog>

    <ConfirmDialog
        bind:open={removeOpen}
        title="Remove device"
        description="This device keeps its data. Other members stop syncing with it when they learn of the removal. Offline members may still sync with it until then."
        confirmLabel="Remove device"
        {busy}
        onconfirm={() => void onRemove()}
    >
        {#snippet details()}
            <p class="mb-3 text-sm break-words">
                <strong>{edited?.name}</strong>
            </p>
            {#if edited && !isLimited(edited.rule)}
                <p class="mb-3 text-sm">
                    This device keeps every User's data, all accounts, password
                    hashes and permissions, and encrypted sign-in keys. It cannot
                    read the sign-in keys. Anyone who controls it can read data
                    that applications did not encrypt.
                </p>
            {/if}
            <p class="mb-3 text-sm">Nobody is signed out.</p>
        {/snippet}
    </ConfirmDialog>
</Page>
