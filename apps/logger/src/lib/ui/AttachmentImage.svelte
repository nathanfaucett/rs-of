<script lang="ts">
import { application } from "$lib/auth/application.svelte";
import type { Attachment } from "$lib/domain";

type ReadAttachment = (
  id: string
) => Promise<{ attachment: Attachment; content: Blob | undefined } | undefined>;

let {
  attachment,
  readAttachment,
  layout = "inline",
  class: className = "",
}: {
  attachment: Attachment;
  readAttachment: ReadAttachment;
  /** `inline` keeps the stored image size; `grid` fills one square tile of an image grid. */
  layout?: "inline" | "grid";
  class?: string;
} = $props();

let url = $state<string | undefined>(undefined);
let unavailable = $state(false);

const tileClass = $derived(
  layout === "grid" ? "aspect-square w-full object-cover" : "max-h-48 max-w-full object-contain"
);

$effect(() => {
  void application.imageRevision;
  url = undefined;
  let cancelled = false;
  let objectUrl: string | undefined;
  void readAttachment(attachment.id).then((result) => {
    if (cancelled) return;
    if (result?.content) objectUrl = URL.createObjectURL(result.content);
    url = objectUrl;
    unavailable = !objectUrl;
  });
  return () => {
    cancelled = true;
    if (objectUrl) URL.revokeObjectURL(objectUrl);
  };
});
</script>

{#if url}
  <img src={url} alt={attachment.caption ?? "Attachment"} class="rounded border border-border {tileClass} {className}" />
{:else if unavailable}
  <p
    class="rounded border border-border bg-muted text-xs text-muted-foreground {layout === 'grid'
      ? 'flex aspect-square w-full items-center justify-center px-2 text-center'
      : 'px-2 py-1'} {className}"
    role="status"
  >
    Image content pending or unavailable
  </p>
{/if}
