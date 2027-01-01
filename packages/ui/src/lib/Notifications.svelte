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
    let height = $state(0);

    // Scroll room lets a control at the end of the page move out from under the stack.
    $effect(() => {
        if (notifications.items.length === 0) return;
        const { style } = document.documentElement;
        style.setProperty("--notifications-height", `${height}px`);
        return () => style.removeProperty("--notifications-height");
    });
</script>

<div
    bind:offsetHeight={height}
    class="pointer-events-none fixed right-0 bottom-0 z-100000 flex w-full flex-col gap-2 p-2 max-lg:pb-[calc(4rem+env(safe-area-inset-bottom))] sm:max-w-md"
>
    {#each notifications.items as notification (notification.id)}
        <div
            class="pointer-events-auto rounded-lg shadow-lg"
            animate:flip={{ duration: prefersReducedMotion.current ? 0 : 200 }}
            in:fly={{ y: 64, duration: prefersReducedMotion.current ? 0 : 300 }}
            out:fly={{ y: 64, duration: prefersReducedMotion.current ? 0 : 200 }}
        >
            <Notification
                {notification}
                ondismiss={(id) => notifications.remove(id)}
            />
        </div>
    {/each}
</div>
