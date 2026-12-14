<script lang="ts">
import CircleAlert from "@lucide/svelte/icons/circle-alert";
import Cloud from "@lucide/svelte/icons/cloud";
import HardDrive from "@lucide/svelte/icons/hard-drive";
import LoaderCircle from "@lucide/svelte/icons/loader-circle";
import { application } from "$lib/auth/application.svelte";

let { compact = false }: { compact?: boolean } = $props();
const status = $derived(application.syncStatus);
const direct = $derived(application.syncMode?.kind === "direct");
const effectiveStatus = $derived(direct ? application.directStatus : status);
const pending = $derived(
	direct ? effectiveStatus !== "idle" : effectiveStatus === "connecting" || effectiveStatus === "syncing"
);
const label = $derived(
	direct
		? `Direct sync — ${application.directStatus === "synced" ? "complete" : "see Device settings"}`
		: !application.isAuthenticated || status === "idle"
		  ? "Local only"
      : status === "connecting"
        ? "Connecting…"
        : status === "syncing"
          ? "Syncing…"
          : status === "error"
            ? "Sync needs attention"
            : "Synced"
);

const imageStatus = $derived(direct ? application.directImageStatus : application.imageSyncStatus);
const imageLabel = $derived(!application.isAuthenticated || imageStatus === "idle" ? "Local only"
  : imageStatus === "connecting" ? "Connecting…"
  : imageStatus === "syncing" ? "Syncing…"
  : imageStatus === "error" ? "Sync needs attention"
  : "Synced");
</script>

{#if compact}
  <div class="flex items-center gap-2 text-xs text-muted-foreground" role="status" title={label}>
    {#if pending}
      <LoaderCircle class="size-4 shrink-0 animate-spin" aria-hidden="true" />
    {:else if effectiveStatus === "error"}
      <CircleAlert class="size-4 shrink-0 text-destructive" aria-hidden="true" />
    {:else if direct ? application.directStatus === "synced" : application.isAuthenticated && status === "synced"}
      <Cloud class="size-4 shrink-0 text-primary" aria-hidden="true" />
    {:else}
      <HardDrive class="size-4 shrink-0" aria-hidden="true" />
    {/if}
    <span>{label}</span>
  </div>
{:else}
  <div class="flex flex-col gap-3">
    <div class="flex items-center justify-between gap-4 text-sm" role="status">
      <span class="text-muted-foreground">Sync status:</span>
      <span
        class="flex items-center gap-2 font-medium {status === "error" ? "text-destructive" : ""}"
      >
        {#if pending}
          <LoaderCircle class="size-4 shrink-0 animate-spin" aria-hidden="true" />
        {:else if effectiveStatus === "error"}
          <CircleAlert class="size-4 shrink-0 text-destructive" aria-hidden="true" />
        {:else if effectiveStatus === "synced"}
          <Cloud class="size-4 shrink-0 text-primary" aria-hidden="true" />
        {:else}
          <HardDrive class="size-4 shrink-0" aria-hidden="true" />
        {/if}
        {label}
      </span>
    </div>
    <div class="flex items-center justify-between gap-4 text-sm" role="status">
      <span class="text-muted-foreground">Image sync:</span>
      <span
        class="flex items-center gap-2 font-medium {imageStatus === "error" ? "text-destructive" : ""}"
      >
        {#if imageStatus === "idle"}
          <HardDrive class="size-4 shrink-0" aria-hidden="true" />
        {:else if imageStatus === "synced"}
          <Cloud class="size-4 shrink-0 text-primary" aria-hidden="true" />
        {:else if imageStatus === "error"}
          <CircleAlert class="size-4 shrink-0 text-destructive" aria-hidden="true" />
        {:else if imageStatus === "connecting" || imageStatus === "syncing"}
          <LoaderCircle class="size-4 shrink-0 animate-spin" aria-hidden="true" />
        {:else}
          <HardDrive class="size-4 shrink-0" aria-hidden="true" />
        {/if}
        {imageLabel}
      </span>
    </div>
  </div>
{/if}
