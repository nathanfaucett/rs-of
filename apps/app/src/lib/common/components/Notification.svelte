<script lang="ts" module>
    interface Props {
        notification: Notification;
    }
</script>

<script lang="ts">
    import type { Notification } from "@ofsdk/svelte-headless";
    import { Alert, Button } from "@ofsdk/ui";

    import { notifications } from "$lib/common/state/notifications.svelte";

    let { notification }: Props = $props();

    const tone = $derived(
        notification.type === "success"
            ? "success"
            : notification.type === "error"
              ? "danger"
              : notification.type === "warning"
                ? "warning"
                : "info",
    );

    function onDelete() {
        notifications.remove(notification.id);
    }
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
                onclick={onDelete}
                aria-label="Dismiss notification"
            >
                <span aria-hidden="true">×</span>
            </Button>
        </div>
    </Alert>
</div>
