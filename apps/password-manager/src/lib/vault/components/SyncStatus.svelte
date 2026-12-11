<script lang="ts">
import { application } from "$lib/auth/application.svelte";

let { compact = false }: { compact?: boolean } = $props();
const status = $derived(application.syncStatus);
const label = $derived(status === "idle" ? "Local only"
  : status === "connecting" ? "Connecting"
  : status === "syncing" ? "Syncing"
  : status === "error" ? (application.syncError ?? "Sync stopped. Local vaults are still available.")
  : "Synced");
const short = $derived({
  idle: "Local", connecting: "Wait", syncing: "Sync", synced: "Done", error: "Error",
}[status]);
</script>

<div class="border-t border-line px-3 py-3">
  <p class="text-xs text-muted-foreground" role="status" title={compact ? label : undefined}>
    {#if compact}
      <span class="sr-only">Sync status: {label}</span>
      <span aria-hidden="true">{short}</span>
    {:else}
      Sync status: {label}
    {/if}
  </p>
</div>
