<script lang="ts">
/**
 * Image field input: take a photo with the device camera or pick files (bounded
 * web-friendly import), caption them, preview, and remove them. Both paths share
 * the same pending attachments; the store writes their bytes to the File System
 * only when the Entry is saved.
 */
import Camera from "@lucide/svelte/icons/camera";
import ImagePlus from "@lucide/svelte/icons/image-plus";
import Trash2 from "@lucide/svelte/icons/trash-2";
import { Button, Input } from "@ofsdk/ui";
import type { Attachment, Field } from "$lib/domain";
import { maxAttachmentsPerField, maxImageBytes } from "$lib/domain";
import { type NewAttachment, prepareAttachment } from "$lib/store/attachments";
import AttachmentImage from "./AttachmentImage.svelte";

type ReadAttachment = (
  id: string
) => Promise<{ attachment: Attachment; content: Blob | undefined } | undefined>;

let {
  field,
  logId,
  entryId,
  attachmentIds,
  onAttachmentIdsChange,
  pending = $bindable(),
  existing,
  readAttachment,
  disabled = false,
}: {
  field: Field;
  logId: string;
  entryId: string | null;
  attachmentIds: string[];
  onAttachmentIdsChange: (ids: string[]) => void;
  pending: NewAttachment[];
  existing: Map<string, Attachment>;
  readAttachment: ReadAttachment;
  disabled?: boolean;
} = $props();

const config = $derived(
  field.config.kind === "image" ? field.config.image : { minCount: 0, maxCount: maxAttachmentsPerField }
);
let fileInput = $state<HTMLInputElement | undefined>(undefined);
let cameraInput = $state<HTMLInputElement | undefined>(undefined);
let error = $state("");
let previews = $state<Map<string, string>>(new Map());

function limitMessage(): string {
  const count = config.maxCount;
  return `At most ${count} image${count === 1 ? "" : "s"} per Entry (application limit ${maxAttachmentsPerField}, ${maxImageBytes / (1024 * 1024)} MiB each).`;
}

async function addFiles(files: FileList | null, input: HTMLInputElement | undefined) {
  if (!files || disabled) return;
  error = "";
  // Track capacity locally: the parent list only settles again after re-render.
  let attached = [...attachmentIds];
  for (const file of Array.from(files)) {
    if (attached.length >= config.maxCount) {
      error = limitMessage();
      break;
    }
    try {
      const prepared = await prepareAttachment(
        logId,
        field.id,
        entryId,
        file,
        "",
        new Date().toISOString()
      );
      previews = new Map(previews).set(
        prepared.attachment.id,
        URL.createObjectURL(new Blob([prepared.bytes.buffer as ArrayBuffer], { type: prepared.attachment.mediaType }))
      );
      pending = [...pending, prepared];
      attached = [...attached, prepared.attachment.id];
      onAttachmentIdsChange(attached);
    } catch (cause) {
      error = cause instanceof Error ? cause.message : "Could not import this image.";
    }
  }
  if (input) input.value = "";
}

function remove(id: string) {
  const preview = previews.get(id);
  if (preview) URL.revokeObjectURL(preview);
  previews = new Map(previews);
  previews.delete(id);
  onAttachmentIdsChange(attachmentIds.filter((entry) => entry !== id));
  pending = pending.filter((item) => item.attachment.id !== id);
}

function setCaption(id: string, caption: string) {
  pending = pending.map((item) =>
    item.attachment.id === id
      ? { ...item, attachment: { ...item.attachment, caption: caption.trim() ? caption.trim() : null } }
      : item
  );
}
</script>

<div class="flex flex-col gap-2">
  <input
    bind:this={fileInput}
    type="file"
    accept="image/*"
    multiple
    class="hidden"
    data-testid="image-file-input"
    onchange={(event) => void addFiles(event.currentTarget.files, event.currentTarget)}
    {disabled}
  />
  <!-- Camera capture: one image per action, rear camera where the device offers it. -->
  <input
    bind:this={cameraInput}
    type="file"
    accept="image/*"
    capture="environment"
    class="hidden"
    data-testid="image-camera-input"
    onchange={(event) => void addFiles(event.currentTarget.files, event.currentTarget)}
    {disabled}
  />
  <!-- Both paths stay full-width labeled targets: a small icon button is hard to hit on a phone. -->
  <div class="grid grid-cols-2 gap-2">
    <Button
      variant="secondary"
      size="lg"
      class="min-h-12 w-full"
      type="button"
      title="Take photo"
      aria-label="Take photo"
      {disabled}
      onclick={() => cameraInput?.click()}
    >
      <Camera class="size-5" aria-hidden="true" />
      Take photo
    </Button>
    <Button
      variant="secondary"
      size="lg"
      class="min-h-12 w-full"
      type="button"
      title="Add image"
      aria-label="Add image"
      {disabled}
      onclick={() => fileInput?.click()}
    >
      <ImagePlus class="size-5" aria-hidden="true" />
      Add image
    </Button>
  </div>
  <span class="text-xs text-muted-foreground">
    {attachmentIds.length} of {config.maxCount} image{config.maxCount === 1 ? "" : "s"} · at most
    {maxAttachmentsPerField} per Entry, {maxImageBytes / (1024 * 1024)} MiB each
  </span>
  {#if error}<p class="text-xs text-red-500" role="alert">{error}</p>{/if}
  <ul class="flex flex-col gap-2">
    {#each attachmentIds as id (id)}
      {@const existingAttachment = existing.get(id)}
      {@const pendingItem = pending.find((item) => item.attachment.id === id)}
      {@const attachment = pendingItem?.attachment ?? existingAttachment}
      {#if attachment}
        <li class="flex items-start gap-2 rounded border border-border p-2">
          <!-- One fixed square thumbnail keeps the row inside its own bounds on a phone. -->
          <span class="size-20 shrink-0 overflow-hidden rounded border border-border bg-muted">
            {#if pendingItem}
              {@const preview = previews.get(id)}
              {#if preview}
                <img src={preview} alt={attachment.caption ?? "New attachment preview"} class="size-full object-cover" />
              {/if}
            {:else}
              <AttachmentImage {attachment} {readAttachment} layout="grid" />
            {/if}
          </span>
          <div class="flex min-w-0 flex-1 flex-col gap-1">
            {#if pendingItem}
              <Input
                value={attachment.caption ?? ""}
                type="text"
                placeholder="Caption (optional)"
                aria-label="Image caption"
                {disabled}
                oninput={(event) => setCaption(id, event.currentTarget.value)}
              />
            {:else if attachment.caption}
              <p class="break-words text-xs text-muted-foreground">{attachment.caption}</p>
            {/if}
            <p class="break-words text-xs text-muted-foreground">
              {attachment.mediaType} · {(attachment.sizeBytes / 1024).toFixed(0)} KiB · {attachment.width}×{attachment.height}
            </p>
          </div>
          <Button variant="ghost" size="icon" class="self-start" type="button" title="Remove image" aria-label="Remove image" {disabled} onclick={() => remove(id)}>
            <Trash2 class="size-4" aria-hidden="true" />
          </Button>
        </li>
      {/if}
    {/each}
  </ul>
</div>
