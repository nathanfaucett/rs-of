<script lang="ts">
/**
 * Field values of one Entry as a definition list. The record card in the history
 * and the Entry details dialog render the same list, so reading an Entry does not
 * depend on where it is shown.
 */
import { cn } from "@ofsdk/ui";
import type { Attachment, Entry, Field as FieldDef } from "$lib/domain";
import AttachmentImage from "./AttachmentImage.svelte";
import { entryValueText } from "./entry-value";

type ReadAttachment = (
  id: string
) => Promise<{ attachment: Attachment; content: Blob | undefined } | undefined>;

let {
  entry,
  fields,
  attachments,
  readAttachment,
  withImages = true,
  enlargeImages = false,
  skipText = "",
  class: className = "",
}: {
  entry: Entry;
  fields: FieldDef[];
  attachments: Map<string, Attachment>;
  readAttachment: ReadAttachment;
  /** An image grid already shows the images, so a tile's values can skip them. */
  withImages?: boolean;
  enlargeImages?: boolean;
  /** Text the image caption already shows, so a tile's list does not repeat it. */
  skipText?: string;
  class?: string;
} = $props();
</script>

<dl class={cn("flex flex-col gap-4", className)}>
  {#each fields as field (field.id)}
    {@const value = entry.values[field.id]}
    {@const text = entryValueText(field, value)}
    <!-- An empty value, such as unused notes, stays out of the record. -->
    {#if value !== undefined && text !== "" && text !== skipText && (withImages || value.kind !== "image")}
      <div>
        <dt class="text-xs font-medium text-muted-foreground">{field.label}{field.archived ? " (archived)" : ""}</dt>
        <dd class="mt-1">
          {#if value.kind === "image"}
            <ul class="grid grid-cols-2 gap-2 sm:grid-cols-3 md:grid-cols-4">
              {#each value.attachmentIds as attachmentId (attachmentId)}
                {@const attachment = attachments.get(attachmentId)}
                {#if attachment}
                  <li>
                    <AttachmentImage {attachment} {readAttachment} enlarge={enlargeImages} />
                    {#if attachment.caption}<p class="mt-1 text-xs text-muted-foreground">{attachment.caption}</p>{/if}
                  </li>
                {/if}
              {/each}
            </ul>
          {:else}
            <p class="whitespace-pre-wrap break-words text-sm leading-6">{entryValueText(field, value)}</p>
          {/if}
        </dd>
      </div>
    {/if}
  {/each}
</dl>
