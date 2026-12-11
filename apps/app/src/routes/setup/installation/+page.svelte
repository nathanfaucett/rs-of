<script lang="ts">
    import {
        Alert,
        Button,
        buttonVariants,
        Card,
        Page,
        PageHeader,
    } from "@ofsdk/ui";

    import { invoke } from "@tauri-apps/api/core";
    import { resolve } from "$app/paths";
    import IndependentSetup from "$lib/common/components/IndependentSetup.svelte";
    import {
        type OnboardingObservation,
        observeOnboarding,
    } from "$lib/common/state/onboarding";

    import type { PageProps } from "./$types";
    import CreateNode from "./CreateNode.svelte";

    let { data }: PageProps = $props();
    let refreshed = $state.raw<{
        source: typeof data;
        observation: OnboardingObservation;
    }>();
    const observation = $derived(
        data.unified
            ? undefined
            : refreshed?.source === data
              ? refreshed.observation
              : data.observation,
    );
    const bundled = $derived(observation?.target.kind === "bundled");
    let busy = $state(false);
    let error = $state("");
    async function refreshObservation() {
        const source = data;
        const next = await observeOnboarding();
        if (source === data) refreshed = { source, observation: next };
    }
    async function runtime(command: string, args?: Record<string, unknown>) {
        if (!bundled || busy) return;
        busy = true;
        error = "";
        try {
            await invoke(command, args);
            await refreshObservation();
        } catch {
            error =
                "Local services could not start. Retained owner state is unchanged; observe or recover it.";
        } finally {
            busy = false;
        }
    }
    async function retryRuntime() {
        await runtime("retry_local_runtime");
    }
    async function trustConsent(allow: boolean) {
        await runtime("set_local_trust_consent", { consent: allow });
    }
    $effect(() => {
        if (observation?.state !== "starting") return;
        const interval = setInterval(() => void refreshObservation(), 500);
        return () => clearInterval(interval);
    });
</script>

{#if data.unified}
    <CreateNode />
{:else if observation}
    <Page width="narrow">
        <PageHeader title="Set up this Node" />
        <Card>
            {#if observation.state === "blocked" && observation.hosts.some((host) => host.status.state === "unfinished")}
                <Alert tone="danger">{observation.message}</Alert>
            {/if}
            {#if observation.state === "starting"}
                <Alert tone="info">
                    Starting bundled services. Readiness has not yet been
                    verified.
                </Alert>
                <Button
                    variant="secondary"
                    size="md"
                    type="button"
                    onclick={refreshObservation}
                >
                    Refresh status
                </Button>
            {:else if observation.state === "blocked" && !observation.hosts.some((host) => host.status.state === "unfinished")}
                <Alert tone="danger">{observation.message}</Alert>
                {#if bundled && observation.action === "trust_consent"}
                    <p>
                        Allow the operating system to trust this Node's retained
                        localhost certificate authority for HTTPS. This adds a
                        trust anchor, may request administrator elevation, and
                        can affect other applications using the OS trust store.
                        It does not replace your certificate or sign you in.
                        Reset does not remove installed OS trust.
                    </p>
                    <div class="flex flex-row gap-4">
                        <Button
                            variant="primary"
                            size="md"
                            type="button"
                            onclick={() => trustConsent(true)}
                            disabled={busy}
                        >
                            Allow certificate trust
                        </Button>
                        <Button
                            variant="secondary"
                            size="md"
                            type="button"
                            onclick={() => trustConsent(false)}
                            disabled={busy}
                        >
                            Not now
                        </Button>
                    </div>
                {/if}
                {#if busy}
                    <Alert tone="info">
                        Checking retained host and HTTPS trust. Waiting for
                        platform work to finish.
                    </Alert>
                {/if}
                {#if observation.action === "repair"}
                    <p>
                        Repair retained evidence before continuing. Reset is not
                        a repair action.
                    </p>
                    {#if bundled}
                        <a href={resolve("/maintenance")}>
                            Open maintenance for exact-reference recovery
                        </a>
                    {/if}
                {/if}
                <div class="flex flex-row gap-4">
                    <Button
                        variant="secondary"
                        size="md"
                        type="button"
                        onclick={refreshObservation}
                        disabled={busy}
                    >
                        Retry observation
                    </Button>
                    {#if bundled && observation.action !== "repair"}
                        <Button
                            variant="primary"
                            size="md"
                            type="button"
                            onclick={retryRuntime}
                            disabled={busy}
                        >
                            Retry local services
                        </Button>
                    {/if}
                </div>
                {#if ["prerequisite", "trust_consent", "trust_declined"].includes(observation.action)}
                    <a href={resolve("/config")}>Connection settings</a>
                {/if}
            {:else if observation.state === "ready"}
                <p>Selected services are ready. Setup does not sign you in.</p>
                <p>
                    Rename this Node in Devices. Choose local data and Residency
                    after signing in; selection starts empty and resource
                    permissions still apply.
                </p>
                <a
                    href={resolve("/signin")}
                    class={buttonVariants({ variant: "default", size: "md" })}
                >
                    Sign in
                </a>
            {:else if observation.hosts.length === 3}
                <a href={resolve("/config")}>Advanced connection settings</a>
                {#key observation.hosts}<IndependentSetup
                        hosts={observation.hosts}
                        {bundled}
                    />{/key}
            {:else}
                <Alert tone="danger">
                    Configure all three owner bases before setup.
                </Alert>
            {/if}
            {#if error}<Alert tone="danger">{error}</Alert>{/if}
        </Card>
    </Page>
{/if}
