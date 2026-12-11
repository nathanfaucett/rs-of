<script lang="ts">
import { application } from "$lib/auth/application.svelte";

let { compact = false }: { compact?: boolean } = $props();
const status = $derived(application.syncStatus);

const label = $derived(!application.isAuthenticated || status === "idle" ? "Local only"
  : status === "connecting" ? "Connecting"
  : status === "syncing" ? "Syncing"
  : status === "error" ? "Sync stopped. Local Logs are still available."
  : "Synced");

const imageLabels = {
  idle: "Local only", connecting: "Connecting", syncing: "Syncing", synced: "Synced",
  error: "Sync stopped. Local images are still available.",
};

const short = $derived(!application.isAuthenticated ? "Local" : {
  idle: "Local", connecting: "Wait", syncing: "Sync", synced: "Done", error: "Error",
}[status]);
</script>

<div class="border-t border-border px-3 py-3">
  <p class="text-xs text-muted-foreground" role="status" title={compact ? label : undefined}>
    {#if compact}
      <span class="sr-only">Sync status: {label}</span>
      <span aria-hidden="true">{short}</span>
    {:else}
      Sync status: {label}
    {/if}
  </p>
  {#if !compact && application.isAuthenticated}
    <p class="text-xs text-muted-foreground" role="status">Image sync: {imageLabels[application.imageSyncStatus]}</p>
  {/if}
</div>
