<script lang="ts" module>
    /** One synchronization channel shared by every application. */
    export type SyncChannelStatus =
        | "idle"
        | "connecting"
        | "signaling"
        | "blocked"
        | "syncing"
        | "synced"
        | "error";

    export interface SyncStatusProps {
        /** Device-to-device Room exchange status. */
        direct: SyncChannelStatus;
        /** Signed-in Storage sync status. */
        cloud: SyncChannelStatus;
        /** Optional text for the cloud error state. */
        cloudError?: string;
        /** True when this profile is bound to a Room. */
        directActive?: boolean;
        /** True when this profile is signed in to a Sync Server. */
        cloudActive?: boolean;
        /** True until the app knows which channels are active. */
        checking?: boolean;
        /** The sync settings. Shows one combined status that links there, for navigation. */
        href?: string;
        /** Approved devices, for the combined status. */
        devices?: number;
        parts?: Record<string, SyncChannelStatus>;
    }
</script>

<script lang="ts">
    import ArrowLeftRight from "@lucide/svelte/icons/arrow-left-right";
    import CircleAlert from "@lucide/svelte/icons/circle-alert";
    import CircleCheck from "@lucide/svelte/icons/circle-check";
    import Cloud from "@lucide/svelte/icons/cloud";
    import CloudOff from "@lucide/svelte/icons/cloud-off";
    import HardDrive from "@lucide/svelte/icons/hard-drive";
    import LoaderCircle from "@lucide/svelte/icons/loader-circle";
    import { isSyncProblem, syncSummary } from "./sync-summary";

    const {
        direct,
        cloud,
        cloudError,
        directActive = false,
        cloudActive = false,
        checking = false,
        href,
        devices = 0,
        parts,
    }: SyncStatusProps = $props();

    /** One text per state. The idle text names what the channel does instead. */
    function text(status: SyncChannelStatus, idle: string): string {
        switch (status) {
            case "error":
                return "Needs attention";
            case "signaling":
                return "Connection server unreachable";
            case "blocked":
                return "Devices could not connect";
            case "connecting":
                return "Connecting…";
            case "syncing":
                return "Syncing…";
            case "synced":
                return "Synced";
            default:
                return idle;
        }
    }

    const summary = $derived(
        syncSummary(
            { status: direct, active: directActive },
            { status: cloud, active: cloudActive },
            checking,
        ),
    );
    /** Each channel keeps its own idle icon; transient states share one spinner. */
    const channels = $derived([
        {
            label: "Device sync",
            status: direct,
            idleIcon: ArrowLeftRight,
            title: `Device sync: ${text(direct, checking ? "Checking…" : directActive ? "Waiting for devices" : "Off")}`,
        },
        {
            label: "Server sync",
            status: cloud,
            idleIcon: Cloud,
            title: `Server sync: ${cloud === "error" && cloudError ? cloudError : text(cloud, checking ? "Checking…" : cloudActive ? "Waiting for the server" : "Off")}`,
        },
    ]);
</script>

{#if href !== undefined}
    <div role="status">
        <a
            {href}
            title={(cloud === "error" && cloudError) || `Sync status: ${summary.text}`}
            class={[
                "flex min-h-10 min-w-0 items-center gap-2 rounded-lg px-3 text-xs font-medium hover:bg-accent focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
                summary.state === "problem" ? "text-destructive" : "text-muted-foreground hover:text-foreground",
            ]}
        >
            {#if summary.state === "problem"}
                <CircleAlert class="size-4 shrink-0" aria-hidden="true" />
            {:else if summary.state === "busy"}
                <LoaderCircle class="size-4 shrink-0 motion-safe:animate-spin" aria-hidden="true" />
            {:else if summary.state === "synced"}
                <CircleCheck class="size-4 shrink-0 text-primary" aria-hidden="true" />
            {:else if summary.state === "local"}
                <HardDrive class="size-4 shrink-0" aria-hidden="true" />
            {:else}
                <CloudOff class="size-4 shrink-0" aria-hidden="true" />
            {/if}
            <span data-rail-text class="min-w-0">
                <span class="sr-only">Sync status:</span>
                {summary.text}
                {#if devices > 0}
                    <span class="block font-normal text-muted-foreground">{devices} approved {devices === 1 ? "device" : "devices"}</span>
                {/if}
            </span>
        </a>
    </div>
{:else}
    <fieldset
        class="m-0 grid min-w-0 gap-3 border-0 p-0 text-sm"
        aria-label="Sync status"
    >
        {#each channels as channel (channel.label)}
            <span
                class="flex items-center gap-2"
                class:text-destructive={isSyncProblem(channel.status)}
                class:text-primary={channel.status === "synced"}
                class:text-muted-foreground={!isSyncProblem(channel.status) &&
                    channel.status !== "synced"}
                role="status"
                title={channel.title}
                aria-label={channel.title}
                data-channel={channel.label}
                data-status={channel.status}
            >
                {#if channel.status === "connecting" || channel.status === "syncing"}
                    <LoaderCircle
                        class="size-4 shrink-0 motion-safe:animate-spin"
                        aria-hidden="true"
                    />
                {:else if isSyncProblem(channel.status)}
                    <CircleAlert class="size-4 shrink-0" aria-hidden="true" />
                {:else if channel.status === "synced"}
                    <CircleCheck class="size-4 shrink-0" aria-hidden="true" />
                {:else}
                    {@const IdleIcon = channel.idleIcon}
                    <IdleIcon
                        class="size-4 shrink-0 opacity-60"
                        aria-hidden="true"
                    />
                {/if}
                {channel.title}
            </span>
        {/each}
        {#each Object.entries(parts ?? {}) as [label, status] (label)}
            <span role="status">{label}: {text(status, "Waiting")}</span>
        {/each}
        <p class="text-muted-foreground">Synced means the last exchange finished. Other devices may still need updates.</p>
    </fieldset>
{/if}
