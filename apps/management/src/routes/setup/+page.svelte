<script lang="ts">
    import {
        Alert,
        Button,
        Card,
        FormField,
        Input,
        Page,
        PageHeader,
    } from "@ofsdk/ui";

    import { onMount } from "svelte";
    import { goto } from "$app/navigation";
    import { resolve } from "$app/paths";
    import {
        type NodeSetupStatus,
        nodeSetupStatus,
        startNodeSetup,
        watchNodeSetupStatus,
    } from "$lib/common/state/nodeSetup";

    import type { PageProps } from "./$types";

    let { data }: PageProps = $props();
    let code = $state("");
    let busy = $state(false);
    let error = $state("");

    let setupState = $derived(data.state);
    let stopWatching: (() => void) | undefined;
    let mounted = false;

    onMount(() => {
        mounted = true;
        if (setupState === "starting") watch();
        return () => {
            mounted = false;
            stopWatching?.();
        };
    });

    async function applyStatus(status: NodeSetupStatus) {
        if (status.route === "/setup") setupState = status.state;
        else await goto(resolve(status.route), { replaceState: true });
    }

    function watch() {
        stopWatching?.();
        stopWatching = watchNodeSetupStatus(
            (status) => {
                if (status.state === "starting") return;
                stopWatching?.();
                void run(() => applyStatus(status));
            },
            () => {
                error =
                    "Node status updates stopped. Select Check Node status to reconnect.";
            },
        );
    }

    async function run(operation: () => Promise<void>) {
        if (busy) return;
        busy = true;
        error = "";
        try {
            await operation();
        } catch (cause) {
            error =
                cause instanceof Error
                    ? cause.message
                    : "Cannot verify Node setup.";
        } finally {
            busy = false;
        }
    }

    function submit(event: SubmitEvent) {
        event.preventDefault();
        return run(async () => {
            await startNodeSetup(code);
            if (!mounted) return;
            code = "";
            setupState = "starting";
            watch();
        });
    }

    function checkStatus() {
        return run(async () => {
            stopWatching?.();
            const status = await nodeSetupStatus();
            if (!mounted) return;
            if (!status) {
                setupState = "unavailable";
                return;
            }
            await applyStatus(status);
            if (mounted && status.state === "starting") watch();
        });
    }
</script>

<Page width="narrow">
    <PageHeader
        title="Set up this Node"
        description="Set up a server and create the first administrator account. To add a Node to an existing Installation, invite it from Devices in that Installation."
    />
    <Card>
        <div class="flex flex-col gap-4">
            {#if error}<Alert tone="danger">{error}</Alert>{/if}
            {#if setupState === "starting"}
                <p role="status">The Node is starting setup…</p>
            {:else if setupState === "unavailable" || setupState === "blocked"}
                <Alert tone="danger">
                    Cannot verify Node setup. Check that the server is running
                    and its HTTPS certificate is trusted. If the server address
                    changed, open Settings.
                </Alert>
            {:else}
                <form class="flex flex-col gap-5" onsubmit={submit}>
                    <FormField
                        label="Node setup code"
                        description="Copy the protected code from the file shown in the server terminal."
                    >
                        {#snippet children({
                            id,
                            "aria-describedby": describedby,
                        })}
                            <Input
                                {id}
                                aria-describedby={describedby}
                                type="password"
                                bind:value={code}
                                autocomplete="off"
                                disabled={busy}
                                required
                            />
                        {/snippet}
                    </FormField>
                    <Button
                        variant="primary"
                        size="md"
                        type="submit"
                        disabled={busy || !code}
                        class="self-start"
                    >
                        {busy ? "Starting setup…" : "Continue"}
                    </Button>
                </form>
            {/if}
            <Button
                variant="secondary"
                size="md"
                type="button"
                disabled={busy}
                onclick={checkStatus}
                class="self-start"
            >
                Check Node status
            </Button>
        </div>
    </Card>
</Page>
