<script lang="ts" module>
    import type { NotificationData } from "./Notification.svelte";

    export interface NotificationStore {
        readonly items: NotificationData[];
        remove(id: string): void;
    }

    export interface NotificationsProps {
        notifications: NotificationStore;
    }
</script>

<script lang="ts">
    import { flip } from "svelte/animate";
    import { prefersReducedMotion } from "svelte/motion";
    import { fly } from "svelte/transition";
    import Notification from "./Notification.svelte";

    let { notifications }: NotificationsProps = $props();
</script>

<div
    class="pointer-events-none fixed top-0 left-1/2 z-100000 flex w-full max-w-md -translate-x-1/2 flex-col gap-2 p-2"
>
    {#each notifications.items as notification (notification.id)}
        <div
            class="pointer-events-auto rounded-lg shadow-lg"
            animate:flip={{ duration: prefersReducedMotion.current ? 0 : 200 }}
            in:fly={{ y: -64, duration: prefersReducedMotion.current ? 0 : 300 }}
            out:fly={{ y: -64, duration: prefersReducedMotion.current ? 0 : 200 }}
        >
            <Notification
                {notification}
                ondismiss={(id) => notifications.remove(id)}
            />
        </div>
    {/each}
</div>
