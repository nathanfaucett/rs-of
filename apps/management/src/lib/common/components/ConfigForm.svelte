<script lang="ts">
    import { Alert, Button, FormField, Input } from "@ofsdk/ui";
    import {
        getDeviceApiUrl,
        setDeviceApiUrl,
    } from "$lib/common/state/deviceClient.svelte";
    import {
        getIdpApiUrl,
        setIdpApiUrl,
    } from "$lib/common/state/idpClient.svelte";
    import {
        getManagementApiUrl,
        setManagementApiUrl,
    } from "$lib/common/state/managementClient.svelte";
    import { notifications } from "$lib/common/state/notifications.svelte";
    import {
        configuredServiceUrl,
        discoverServices,
        localNodeOrigin,
        normalizeOrigin,
        type ServiceApiUrls,
        type ServiceDiscovery,
        type ServiceOwner,
        serviceOwners,
        validateServiceApiUrl,
    } from "$lib/common/state/serviceApi";
    import {
        getStorageApiUrl,
        setStorageApiUrl,
    } from "$lib/common/state/storageApiUrl.svelte";
    import { m } from "$lib/paraglide/messages";

    interface Props {
        onSaved?: () => void;
    }

    let { onSaved = () => {} }: Props = $props();

    const serviceLabels: Record<ServiceOwner, string> = {
        idp: m.env_config_idp_url(),
        management: m.env_config_management_url(),
        device: "Device API URL",
        storage: "Storage API URL",
    };

    const servicePlaceholders: Record<ServiceOwner, string> = {
        idp: "https://node.example:3444/idp",
        management: "https://node.example:3444/management",
        device: "https://node.example:3444/device",
        storage: "https://node.example:3444/storage",
    };

    function configuredOrigin(): string {
        for (const configured of [
            getIdpApiUrl(),
            getManagementApiUrl(),
            getDeviceApiUrl(),
            getStorageApiUrl(),
        ]) {
            if (!configured) continue;
            try {
                return normalizeOrigin(configured);
            } catch {}
        }
        return localNodeOrigin;
    }

    type Addresses = Record<ServiceOwner, string>;

    function storedAddresses(): Addresses {
        return {
            idp: getIdpApiUrl() ?? "",
            management: getManagementApiUrl() ?? "",
            device: getDeviceApiUrl() ?? "",
            storage: getStorageApiUrl() ?? "",
        };
    }

    let origin = $state(configuredOrigin());
    let addresses = $state<Addresses>(storedAddresses());
    let discovery = $state.raw<ServiceDiscovery>();
    let discoveryError = $state("");
    let discovering = $state(false);
    let saving = $state(false);

    /** Editing one address drops the unified fill; that service keeps its own value. */
    function editAddress(): void {
        discovery = undefined;
        discoveryError = "";
    }

    function editOrigin(value: string): void {
        origin = value;
        discovery = undefined;
        discoveryError = "";
    }

    async function fillFromOrigin(): Promise<boolean> {
        let unified: string;
        try {
            unified = normalizeOrigin(origin);
        } catch {
            discoveryError =
                "Enter a server origin such as https://node.example or localhost:5173. Do not add a path.";
            return false;
        }
        discovering = true;
        try {
            const detected = await discoverServices(unified);
            if (detected?.kind !== "unified") {
                discoveryError =
                    detected === null
                        ? "No supported service /version endpoints were found at this origin."
                        : "This origin answers for one service only. Enter each service address below.";
                return false;
            }
            discovery = detected;
            addresses = { ...detected.urls };
            return true;
        } finally {
            discovering = false;
        }
    }

    async function onSubmit(event: SubmitEvent): Promise<void> {
        event.preventDefault();
        if (saving) return;
        saving = true;
        try {
            const problems: Partial<Record<ServiceOwner, string>> = {};
            const resolved = {} as ServiceApiUrls;
            for (const owner of serviceOwners) {
                try {
                    const base = configuredServiceUrl(addresses[owner], owner);
                    if (!base) {
                        problems[owner] = "Enter this service address.";
                        continue;
                    }
                    if (!(await validateServiceApiUrl(base, owner))) {
                        problems[owner] =
                            "This address does not answer as this service.";
                        continue;
                    }
                    resolved[owner] = base;
                } catch {
                    problems[owner] =
                        "Enter a valid HTTPS or loopback HTTP service address, without a path.";
                }
            }
            const failed = serviceOwners.filter((owner) => problems[owner]);
            if (failed.length > 0) {
                notifications.add(
                    `Check the ${failed.map((owner) => serviceLabels[owner]).join(", ")} address${
                        failed.length === 1 ? "" : "es"
                    }.`,
                    "error",
                );
                return;
            }
            setStorageApiUrl(resolved.storage);
            setIdpApiUrl(resolved.idp);
            setDeviceApiUrl(resolved.device);
            setManagementApiUrl(resolved.management);
            addresses = { ...resolved };
            discovery = { kind: "unified", urls: resolved };
            onSaved();
        } finally {
            saving = false;
        }
    }
</script>

<form onsubmit={onSubmit} class="flex flex-col gap-4">
    <FormField
        label="Server origin"
        description="One Node origin fills every service address below. Use HTTPS. Plain HTTP is allowed only on loopback. Do not add a path."
    >
        {#snippet children({
            id,
            "aria-describedby": describedby,
            "aria-invalid": invalid,
        })}
            <Input
                {id}
                aria-describedby={describedby}
                aria-invalid={invalid}
                type="text"
                aria-label="Server origin"
                placeholder="https://node.example:3444"
                bind:value={origin}
                oninput={(event) => editOrigin(event.currentTarget.value)}
            />
        {/snippet}
    </FormField>
    <Button
        variant="secondary"
        size="md"
        type="button"
        onclick={() => void fillFromOrigin()}
        disabled={discovering || saving || !origin.trim()}
    >
        {discovering ? "Checking services…" : "Set all service addresses"}
    </Button>
    {#if discovery?.kind === "unified"}
        <Alert tone="success">
            All four service addresses come from this Node origin.
        </Alert>
    {/if}
    {#if discoveryError}<Alert tone="danger">{discoveryError}</Alert>{/if}

    <div class="border-t border-border pt-4">
        <h3 class="text-sm font-semibold">Service addresses</h3>
        <p class="mt-1 text-sm text-muted-foreground">
            Each service can use its own address, or keep the addresses from one
            Node origin.
        </p>
        <div class="mt-3 grid gap-3">
            {#each serviceOwners as owner (owner)}
                <FormField
                    label={serviceLabels[owner]}
                    description={discovery?.kind === "unified"
                        ? "From the Node origin above."
                        : "The app checks this address against its service /version endpoint."}
                >
                    {#snippet children({ id, "aria-describedby": describedby })}
                        <Input
                            {id}
                            aria-describedby={describedby}
                            type="text"
                            aria-label={serviceLabels[owner]}
                            placeholder={servicePlaceholders[owner]}
                            bind:value={addresses[owner]}
                            disabled={saving}
                            oninput={() => editAddress()}
                        />
                    {/snippet}
                </FormField>
            {/each}
        </div>
    </div>
    <Button
        variant="primary"
        size="md"
        type="submit"
        disabled={saving || discovering}
    >
        {saving ? "Checking…" : m.env_config_save()}
    </Button>
</form>
