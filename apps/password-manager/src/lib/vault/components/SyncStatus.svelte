<script lang="ts">
import CircleAlert from "@lucide/svelte/icons/circle-alert";
import Cloud from "@lucide/svelte/icons/cloud";
import HardDrive from "@lucide/svelte/icons/hard-drive";
import LoaderCircle from "@lucide/svelte/icons/loader-circle";
import { application } from "$lib/auth/application.svelte";

const status = $derived(application.syncStatus);
const direct = $derived(application.syncMode?.kind === "direct");
const effective = $derived(direct ? application.directStatus : status);
const pending = $derived(effective === "connecting" || effective === "syncing");
const label = $derived(direct ? application.directStatus === "synced" ? "Direct sync — complete" : "Direct sync — see Device settings" : !application.isAuthenticated || status === "idle" ? "Local only"
  : status === "connecting" ? "Connecting…"
  : status === "syncing" ? "Syncing…"
  : status === "error" ? "Sync needs attention"
  : "Synced");
</script>

<div class="border-t border-border px-3 py-3">
  <div class="flex items-center gap-2 text-xs text-muted-foreground" role="status" title={label}>
    {#if pending}
      <LoaderCircle class="size-4 shrink-0 animate-spin" aria-hidden="true" />
    {:else if effective === "error"}
      <CircleAlert class="size-4 shrink-0 text-destructive" aria-hidden="true" />
    {:else if effective === "synced"}
      <Cloud class="size-4 shrink-0" aria-hidden="true" />
    {:else}
      <HardDrive class="size-4 shrink-0" aria-hidden="true" />
    {/if}
    <span>{label}</span>
  </div>
</div>
