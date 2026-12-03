<script lang="ts">
import { authState } from "$lib/auth/auth.svelte";
import { syncStateModule } from "$lib/shared/state/sync.svelte";

let { compact = false }: { compact?: boolean } = $props();
const status = $derived(syncStateModule.status);
const label = $derived(!authState.isAuthenticated || status.status === "idle" ? "Local only"
  : status.status === "connecting" ? "Connecting"
  : status.status === "syncing" ? "Syncing"
  : status.status === "different-account" ? "Vaults are linked to another account or Installation. Local vaults are still available."
  : status.status === "error" ? "Sync stopped. Local vaults are still available."
  : "Synced");
const short = $derived(!authState.isAuthenticated ? "Local" : {
  idle: "Local", connecting: "Wait", syncing: "Sync", synced: "Done", error: "Error", "different-account": "Error",
}[status.status]);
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
