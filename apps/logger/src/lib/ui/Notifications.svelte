<script lang="ts">
import { flip } from "svelte/animate";
import { fly } from "svelte/transition";
import { notifications } from "$lib/state/notifications.svelte";
import Notification from "./Notification.svelte";
</script>

<div class="pointer-events-none fixed inset-x-3 bottom-3 z-50 sm:inset-x-auto sm:bottom-5 sm:right-5 sm:w-96">
  <div class="flex flex-col gap-2">
    {#each notifications.items as notification (notification.id)}
      <div class="pointer-events-auto" animate:flip in:fly={{ y: 24, duration: 200 }} out:fly={{ y: 24, duration: 150 }}>
        <Notification {notification} />
      </div>
    {/each}
  </div>
</div>
