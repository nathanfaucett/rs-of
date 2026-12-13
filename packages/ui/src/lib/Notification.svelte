<script lang="ts" module>
    export type NotificationTone = "success" | "error" | "warning" | "info";

    export interface NotificationData {
        id: string;
        message: string;
        type: NotificationTone;
    }

    export interface NotificationProps {
        notification: NotificationData;
        ondismiss: (id: string) => void;
    }
</script>

<script lang="ts">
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
    <Alert {tone}>
        <div class="flex items-center justify-between gap-2">
            <span>{notification.message}</span>
            <Button
                variant="ghost"
                size="icon"
                class="shrink-0"
                type="button"
                onclick={() => ondismiss(notification.id)}
                aria-label="Dismiss notification"
            >
                <span aria-hidden="true">×</span>
            </Button>
        </div>
    </Alert>
</div>
