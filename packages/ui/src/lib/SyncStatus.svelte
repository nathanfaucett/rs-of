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
        /** Tighter spacing for navigation bars and sidebars. */
        compact?: boolean;
        parts?: Record<string, SyncChannelStatus>;
    }
</script>

<script lang="ts">
    import ArrowLeftRight from "@lucide/svelte/icons/arrow-left-right";
    import CircleAlert from "@lucide/svelte/icons/circle-alert";
    import CircleCheck from "@lucide/svelte/icons/circle-check";
    import Cloud from "@lucide/svelte/icons/cloud";
    import LoaderCircle from "@lucide/svelte/icons/loader-circle";

    const {
        direct,
        cloud,
        cloudError,
        directActive = false,
        cloudActive = false,
        compact = false,
        parts,
    }: SyncStatusProps = $props();

    /** One text per state. The idle text names what the channel does instead. */
    function text(status: SyncChannelStatus, idle: string): string {
        switch (status) {
            case "error":
                return "Needs attention";
            case "signaling":
                return "Signaling server unreachable";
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

    /** All failure states use the same alert icon. */
    const stopped = (status: SyncChannelStatus) =>
        status === "error" || status === "signaling" || status === "blocked";
    /** Each channel keeps its own idle icon; transient states share one spinner. */
    const channels = $derived([
        {
            label: "Direct sync",
            status: direct,
            idleIcon: ArrowLeftRight,
            title: `Direct sync: ${text(direct, directActive ? "Waiting for devices" : "Not used")}`,
        },
        {
            label: "Cloud sync",
            status: cloud,
            idleIcon: Cloud,
            title: `Cloud sync: ${cloud === "error" && cloudError ? cloudError : text(cloud, cloudActive ? "Waiting for the server" : "Local only")}`,
        },
    ]);
</script>

<fieldset
    class={compact ? "m-0 flex items-center border-0 p-0" : "m-0 grid min-w-0 border-0 p-0 text-sm"}
    class:gap-3={!compact}
    class:gap-2={compact}
    aria-label="Sync status"
>
    {#each channels as channel (channel.label)}
        <span
            class={compact ? "flex size-6 items-center justify-center rounded-full" : "flex items-center gap-2"}
            class:text-destructive={stopped(channel.status)}
            class:text-primary={channel.status === "synced"}
            class:text-muted-foreground={!stopped(channel.status) &&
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
            {:else if stopped(channel.status)}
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
            {#if !compact}{channel.title}{/if}
        </span>
    {/each}
    {#if !compact}
        {#each Object.entries(parts ?? {}) as [label, status] (label)}
            <span role="status">{label}: {text(status, "Waiting")}</span>
        {/each}
        <p class="text-muted-foreground">Synced means the last exchange finished. Other devices may still need updates.</p>
    {/if}
</fieldset>
