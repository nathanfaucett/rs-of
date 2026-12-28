<script lang="ts">
import { application } from "$lib/auth/application.svelte";
import type { Attachment } from "$lib/domain";
import type { LoggerStore } from "$lib/store/logger";


let {
  attachment,
  readAttachment,
  layout = "inline",
  enlarge = false,
  class: className = "",
}: {
  attachment: Attachment;
  readAttachment: LoggerStore["readAttachment"];
  /** `inline` keeps the stored image size; `grid` fills one square tile of an image grid. */
  layout?: "inline" | "grid";
  enlarge?: boolean;
  class?: string;
} = $props();

let url = $state<string | undefined>(undefined);
let status = $state<"pending" | "blocked" | "failed" | undefined>();
let retry = $state(0);

function retryUnavailable() {
  if (status) retry++;
}

const tileClass = $derived(
  layout === "grid" ? "aspect-square w-full object-cover" : "max-h-48 max-w-full object-contain"
);

$effect(() => {
  void application.imageRevision;
  void retry;
  url = undefined;
  status = undefined;
  let cancelled = false;
  let objectUrl: string | undefined;
  void readAttachment(attachment.id)
    .then((result) => {
      if (cancelled) return;
      if (result?.content) objectUrl = URL.createObjectURL(result.content);
      url = objectUrl;
      if (result?.status !== "local") status = result?.status;
    })
    .catch(() => {
      if (cancelled) return;
      url = undefined;
      status = "failed";
    });
  return () => {
    cancelled = true;
    if (objectUrl) URL.revokeObjectURL(objectUrl);
  };
});
</script>

<svelte:window onfocus={retryUnavailable} onpageshow={retryUnavailable} />

{#if url}
  {#if enlarge}
    <a href={url} target="_blank" rel="noopener noreferrer" aria-label={`Open ${attachment.caption || "attachment"} in a new tab`}>
      <img src={url} alt={attachment.caption ?? "Attachment"} class="rounded border border-border {tileClass} {className}" />
    </a>
  {:else}
    <img src={url} alt={attachment.caption ?? "Attachment"} class="rounded border border-border {tileClass} {className}" />
  {/if}
{:else if status}
  <p
    class="rounded border border-border bg-muted text-xs text-muted-foreground {layout === 'grid'
      ? 'flex aspect-square w-full items-center justify-center px-2 text-center'
      : 'px-2 py-1'} {className}"
    role="status"
  >
    {#if status === "pending"}
      Waiting for image sync
    {:else if status === "blocked"}
      Close other Logger tabs, then reload to open images
    {:else}
      Could not read the image. Reload Logger to try again.
    {/if}
  </p>
{/if}
