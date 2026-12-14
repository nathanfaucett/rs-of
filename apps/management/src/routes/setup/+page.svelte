<script lang="ts">
    import Laptop from "@lucide/svelte/icons/laptop";
    import Server from "@lucide/svelte/icons/server";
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
        chooseNodeSetup,
        type NodeSetupStatus,
        nodeSetupStatus,
        watchNodeSetupStatus,
    } from "$lib/common/state/nodeSetup";

    import type { PageProps } from "./$types";

    let { data }: PageProps = $props();
    const choices = [
        {
            value: "create",
            title: "Start a new Installation",
            description:
                "Set up a server and create the first administrator account.",
            icon: Server,
        },
        {
            value: "join",
            title: "Join an existing Installation",
            description:
                "Pair this Device with a server. An administrator must approve it.",
            icon: Laptop,
        },
    ] as const;
    let choice = $state<"create" | "join">();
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
        const selected = choice;
        if (!selected) return;
        return run(async () => {
            await chooseNodeSetup(selected, code);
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
        description="Start a server for a new Installation or add this Device to one that already exists."
    />
    <Card>
        <div class="flex flex-col gap-4">
            {#if error}<Alert tone="danger">{error}</Alert>{/if}
            {#if setupState === "starting"}
                <p role="status">
                    Your choice was saved. The Node is starting setup…
                </p>
            {:else if setupState === "unavailable" || setupState === "blocked"}
                <Alert tone="danger">
                    Cannot verify Node setup. Check that the server is running
                    and its HTTPS certificate is trusted. If the server address
                    changed, open Settings.
                </Alert>
            {:else}
                <form class="flex flex-col gap-5" onsubmit={submit}>
                    <fieldset class="grid gap-2" disabled={busy}>
                        <legend class="mb-2 text-sm font-semibold">
                            Choose a setup path
                        </legend>
                        {#each choices as option (option.value)}
                            <label
                                class="flex cursor-pointer items-start gap-3 rounded-lg border border-border p-3 hover:bg-accent/40 has-checked:border-ring has-checked:bg-accent/40"
                            >
                                <input
                                    type="radio"
                                    name="setup-path"
                                    value={option.value}
                                    bind:group={choice}
                                    class="mt-1 size-4 shrink-0 accent-primary"
                                />
                                <option.icon
                                    size={19}
                                    class="mt-0.5 shrink-0 text-muted-foreground"
                                    aria-hidden="true"
                                />
                                <span class="min-w-0">
                                    <span class="block text-sm font-semibold">
                                        {option.title}
                                    </span>
                                    <span
                                        class="mt-0.5 block text-sm text-muted-foreground"
                                    >
                                        {option.description}
                                    </span>
                                </span>
                            </label>
                        {/each}
                    </fieldset>
                    {#if choice}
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
                    {/if}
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
