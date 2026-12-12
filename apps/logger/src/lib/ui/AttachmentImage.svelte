<script lang="ts">
import { application } from "$lib/auth/application.svelte";
import type { Attachment } from "$lib/domain";

type ReadAttachment = (
  id: string
) => Promise<{ attachment: Attachment; content: Blob | undefined } | undefined>;

let {
  attachment,
  readAttachment,
  class: className = "",
}: {
  attachment: Attachment;
  readAttachment: ReadAttachment;
  class?: string;
} = $props();

let url = $state<string | undefined>(undefined);
let unavailable = $state(false);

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
  <img src={url} alt={attachment.caption ?? "Attachment"} class="max-h-48 rounded border border-border object-contain {className}" />
{:else if unavailable}
  <p class="rounded border border-border bg-muted px-2 py-1 text-xs text-muted-foreground" role="status">
    Image content pending or unavailable
  </p>
{/if}
