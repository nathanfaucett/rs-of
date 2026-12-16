<script lang="ts" module>
    /** One synchronization channel shared by every application. */
    export type SyncChannelStatus =
        "idle" | "connecting" | "syncing" | "synced" | "error";

    export interface SyncStatusProps {
        /** Device-to-device Room exchange status. */
        direct: SyncChannelStatus;
        /** Signed-in Storage backup status. */
        cloud: SyncChannelStatus;
        /** True when this profile is bound to a Room. */
        directActive?: boolean;
        /** True when this profile is signed in to a Sync Server. */
        cloudActive?: boolean;
        /** File content status, for applications that replicate files. */
        files?: SyncChannelStatus;
        filesActive?: boolean;
        /** Tighter spacing for navigation bars and sidebars. */
        compact?: boolean;
    }
</script>

<script lang="ts">
    import CircleAlert from "@lucide/svelte/icons/circle-alert";
    import CircleCheck from "@lucide/svelte/icons/circle-check";
    import HardDrive from "@lucide/svelte/icons/hard-drive";
    import LoaderCircle from "@lucide/svelte/icons/loader-circle";

    const {
        direct,
        cloud,
        directActive = false,
        cloudActive = false,
        files,
        filesActive = false,
        compact = false,
    }: SyncStatusProps = $props();

    /** One text per state. The idle text names what the channel does instead. */
    function text(status: SyncChannelStatus, idle: string): string {
        switch (status) {
            case "error":
                return "Needs attention";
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

    /** Every channel renders the same way; only the icon state and the title differ. */
    const channels = $derived([
        {
            label: "Direct sync",
            status: direct,
            title: `Direct sync: ${text(direct, directActive ? "Waiting for devices" : "Not used")}`,
        },
        {
            label: "Cloud backup",
            status: cloud,
            title: `Cloud backup: ${text(cloud, cloudActive ? "Waiting for the server" : "Local only")}`,
        },
        ...(files === undefined
            ? []
            : [
                  {
                      label: "File sync",
                      status: files,
                      title: `File sync: ${text(files, filesActive ? "Waiting for files" : "Local only")}`,
                  },
              ]),
    ]);
</script>

<div
    class="flex items-center"
    class:gap-3={!compact}
    class:gap-2={compact}
    role="group"
    aria-label="Sync status"
>
    {#each channels as channel (channel.label)}
        <span
            class="flex size-6 items-center justify-center rounded-full"
            class:text-destructive={channel.status === "error"}
            class:text-primary={channel.status === "synced"}
            class:text-muted-foreground={channel.status !== "error" &&
                channel.status !== "synced"}
            role="status"
            title={channel.title}
            aria-label={channel.title}
            data-channel={channel.label}
            data-status={channel.status}
        >
            {#if channel.status === "connecting" || channel.status === "syncing"}
                <LoaderCircle
                    class="size-4 shrink-0 animate-spin"
                    aria-hidden="true"
                />
            {:else if channel.status === "error"}
                <CircleAlert class="size-4 shrink-0" aria-hidden="true" />
            {:else if channel.status === "synced"}
                <CircleCheck class="size-4 shrink-0" aria-hidden="true" />
            {:else}
                <HardDrive
                    class="size-4 shrink-0 opacity-60"
                    aria-hidden="true"
                />
            {/if}
        </span>
    {/each}
</div>
