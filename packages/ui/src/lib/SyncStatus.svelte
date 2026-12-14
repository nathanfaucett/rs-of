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
        /** Short form for navigation and sidebars. */
        compact?: boolean;
    }
</script>

<script lang="ts">
    import CircleAlert from "@lucide/svelte/icons/circle-alert";
    import CircleCheck from "@lucide/svelte/icons/circle-check";
    import Cloud from "@lucide/svelte/icons/cloud";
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

    const channel = (status: SyncChannelStatus, idle: string) => ({
        text:
            status === "error"
                ? "Needs attention"
                : status === "connecting"
                  ? "Connecting…"
                  : status === "syncing"
                    ? "Syncing…"
                    : status === "synced"
                      ? "Synced"
                      : idle,
        pending: status === "connecting" || status === "syncing",
        failed: status === "error",
    });

    const directChannel = $derived(
        channel(direct, directActive ? "Waiting for devices" : "Not used"),
    );
    const cloudChannel = $derived(
        channel(cloud, cloudActive ? "Waiting for the server" : "Local only"),
    );
    const filesChannel = $derived(
        files === undefined
            ? undefined
            : channel(files, filesActive ? "Waiting for files" : "Local only"),
    );
</script>

{#snippet line(
    label: string,
    state: { text: string; pending: boolean; failed: boolean },
    cloud: boolean,
)}
    <span
        class="flex items-center gap-2 text-xs text-muted-foreground"
        role="status"
        title={`${label}: ${state.text}`}
    >
        {#if state.pending}
            <LoaderCircle
                class="size-4 shrink-0 animate-spin"
                aria-hidden="true"
            />
        {:else if state.failed}
            <CircleAlert
                class="size-4 shrink-0 text-destructive"
                aria-hidden="true"
            />
        {:else if state.text === "Synced"}
            {#if cloud}<Cloud
                    class="size-4 shrink-0"
                    aria-hidden="true"
                />{:else}<CircleCheck
                    class="size-4 shrink-0"
                    aria-hidden="true"
                />{/if}
        {:else}
            <HardDrive class="size-4 shrink-0" aria-hidden="true" />
        {/if}
        <span>{label}:</span>
        <span
            class={state.failed
                ? "font-medium text-destructive"
                : "font-medium"}
        >
            {state.text}
        </span>
    </span>
{/snippet}

<div class={compact ? "grid gap-1" : "grid gap-2"}>
    {@render line("Direct sync", directChannel, false)}
    {@render line("Cloud backup", cloudChannel, true)}
    {#if filesChannel}{@render line("File sync", filesChannel, true)}{/if}
</div>
