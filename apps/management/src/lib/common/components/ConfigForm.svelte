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
        discoverServices,
        localNodeOrigin,
        normalizeOrigin,
        type ServiceApiUrls,
        type ServiceDiscovery,
        serviceOwners,
        serviceUrlFromOrigin,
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

    function originAddresses(input: string): ServiceApiUrls | undefined {
        try {
            const origin = normalizeOrigin(input);
            return Object.fromEntries(
                serviceOwners.map((owner) => [
                    owner,
                    serviceUrlFromOrigin(origin, owner),
                ]),
            ) as ServiceApiUrls;
        } catch {
            return undefined;
        }
    }

    let serviceBase = $state(configuredOrigin());
    let discovery = $state.raw<ServiceDiscovery>();
    let discoveryError = $state("");
    let discovering = $state(false);
    const addresses = $derived.by(() => {
        if (discovery?.kind === "unified") return discovery.urls;
        return (
            originAddresses(serviceBase) ?? {
                idp: getIdpApiUrl() ?? "",
                management: getManagementApiUrl() ?? "",
                device: getDeviceApiUrl() ?? "",
                storage: getStorageApiUrl() ?? "",
            }
        );
    });

    function clearDiscovery() {
        discovery = undefined;
        discoveryError = "";
    }

    async function detect(): Promise<boolean> {
        if (discovering) return false;
        clearDiscovery();
        discovering = true;
        try {
            try {
                serviceBase = normalizeOrigin(serviceBase);
            } catch {
                discoveryError =
                    "Enter a server origin such as https://node.example or localhost:5173. Do not add a path.";
                return false;
            }
            const detected = await discoverServices(serviceBase);
            if (!detected) {
                discoveryError =
                    "No supported unified /version endpoints were found at this origin.";
                return false;
            }
            if (detected.kind !== "unified") {
                discoveryError =
                    "Enter a unified Node origin. Separate services are not supported here.";
                return false;
            }
            discovery = detected;
            return true;
        } finally {
            discovering = false;
        }
    }

    async function onSubmit(event: SubmitEvent) {
        event.preventDefault();
        if (discovering) return;
        if (!(await detect())) {
            notifications.add(m.errors_message_invalid(), "error");
            return;
        }
        if (discovery?.kind !== "unified") {
            notifications.add(m.errors_message_invalid(), "error");
            return;
        }

        setStorageApiUrl(discovery.urls.storage);
        setIdpApiUrl(discovery.urls.idp);
        setDeviceApiUrl(discovery.urls.device);
        setManagementApiUrl(discovery.urls.management);
        onSaved();
    }
</script>

<form onsubmit={onSubmit} class="flex flex-col gap-4">
    <FormField
        label="Server origin"
        description="Enter your Node origin. Use HTTPS. Plain HTTP is allowed only on loopback. Do not add a path."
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
                bind:value={serviceBase}
                oninput={clearDiscovery}
            />
        {/snippet}
    </FormField>
    <Button
        variant="secondary"
        size="md"
        type="button"
        onclick={() => void detect()}
        disabled={discovering || !serviceBase.trim()}
    >
        {discovering ? "Checking services…" : "Detect services"}
    </Button>
    {#if discovery}
        <Alert tone="success">
            Unified services detected. Save this server connection.
        </Alert>
    {/if}
    {#if discoveryError}<Alert tone="danger">{discoveryError}</Alert>{/if}
    <div class="border-t border-border pt-4">
        <h3 class="text-sm font-semibold">Service addresses</h3>
        <p class="mt-1 text-sm text-muted-foreground">
            The app adds the fixed IdP, Management, Device, and Storage paths.
        </p>
        <ul class="mt-2 grid gap-1 text-sm">
            <li>{m.env_config_idp_url()}: <code>{addresses.idp}</code></li>
            <li>
                {m.env_config_management_url()}:
                <code>{addresses.management}</code>
            </li>
            <li>Device API URL: <code>{addresses.device}</code></li>
            <li>Storage API URL: <code>{addresses.storage}</code></li>
        </ul>
    </div>
    <Button variant="primary" size="md" type="submit">
        {m.env_config_save()}
    </Button>
</form>
