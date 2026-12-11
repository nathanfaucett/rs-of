<script lang="ts">
import { application } from "$lib/auth/application.svelte";

let { compact = false }: { compact?: boolean } = $props();
const status = $derived(application.syncStatus);
const fsStatus = $derived(application.fileSystemSyncStatus.status);
const label = $derived(!application.isAuthenticated || status === "idle" ? "Local only"
  : status === "connecting" ? "Connecting"
  : status === "syncing" ? "Syncing"
  : status === "error" ? "Sync stopped. Local Logs are still available."
  : "Synced");
const fsLabel = $derived(!application.isAuthenticated || fsStatus === "idle" ? "Local only"
  : fsStatus === "connecting" ? "Connecting"
  : fsStatus === "syncing" ? "Syncing"
  : fsStatus === "error" ? "Image sync stopped. Local images are still available."
  : "Synced");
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
      {#if application.isAuthenticated}
        <br />Image sync: {fsLabel}
      {/if}
    {/if}
  </p>
</div>
