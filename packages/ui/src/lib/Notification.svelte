<script lang="ts" module>
    export type NotificationTone = "success" | "error" | "warning" | "info";

    export interface NotificationData {
        id: string;
        title: string;
        message?: string;
        type: NotificationTone;
    }

    export interface NotificationProps {
        notification: NotificationData;
        ondismiss: (id: string) => void;
    }
</script>

<script lang="ts">
    import X from "@lucide/svelte/icons/x";
    import { Alert, Button } from "./index";

    const tones = {
        success: "success",
        error: "danger",
        warning: "warning",
        info: "info",
    } as const;

    let { notification, ondismiss }: NotificationProps = $props();

    const tone = $derived(tones[notification.type]);
</script>

<div class="m-1">
    <Alert {tone} title={notification.title}>
        {#snippet actions()}
            <Button
                variant="ghost"
                size="icon"
                class="-my-1 -mr-2 size-6 shrink-0 self-start"
                type="button"
                onclick={() => ondismiss(notification.id)}
                aria-label="Dismiss notification"
            >
                <X class="size-3.5" aria-hidden="true" />
            </Button>
        {/snippet}
        {#if notification.message}{notification.message}{/if}
    </Alert>
</div>
