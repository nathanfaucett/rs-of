<script lang="ts">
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
  url = undefined;
  unavailable = false;
  let revoked: string | undefined;
  void readAttachment(attachment.id).then((result) => {
    if (result?.content) {
      url = URL.createObjectURL(result.content);
      revoked = url;
    } else {
      unavailable = true;
    }
  });
  return () => {
    if (revoked) URL.revokeObjectURL(revoked);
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
