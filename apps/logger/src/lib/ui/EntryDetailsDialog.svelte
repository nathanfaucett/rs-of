<script lang="ts">
/**
 * Read, edit, and delete view of one Entry, opened over the Log history.
 * Selecting a tile or a card opens it, so a record never needs its editor to be
 * read. Edit reuses the Entry form inside the same dialog, and Delete confirms
 * in the shared confirmation dialog that names the record it will remove.
 */
import Pencil from "@lucide/svelte/icons/pencil";
import Trash2 from "@lucide/svelte/icons/trash-2";
import { Alert, Button, ConfirmDialog, Dialog } from "@ofsdk/ui";
import { browserTimeZone, type Entry, formatInstant, timeLabelFor } from "$lib/domain";
import type { LogController } from "$lib/state/logger.svelte";
import type { EntryDraft } from "$lib/store/logger";
import EntryForm from "./EntryForm.svelte";
import EntryValues from "./EntryValues.svelte";

let {
  open = $bindable(false),
  controller,
  entry = null,
}: {
  open?: boolean;
  controller: LogController;
  entry?: Entry | null;
} = $props();

const log = $derived(controller.log);
const fields = $derived(controller.activeFields);
const readAttachment = (id: string) => controller.readAttachment(id);

/** view reads the record; edit reuses the Entry form inside the same dialog. */
let editing = $state(false);
let confirmingDelete = $state(false);
let busy = $state(false);
let error = $state("");

function closeDialog() {
  open = false;
  editing = false;
  confirmingDelete = false;
  error = "";
}

/** The time label names the Entry; a Log without a time-label field falls back to its time. */
function entryTitle(entry: Entry): string {
  const timeZone = log?.timeZone;
  if (timeZone) {
    for (const field of fields) {
      if (field.config.kind !== "timeLabel") continue;
      const label = timeLabelFor(field, timeZone, entry.occurredAt);
      if (label) return label;
    }
  }
  return formatInstant(timeZone ?? browserTimeZone(), entry.occurredAt);
}

async function saveEntry(draft: EntryDraft) {
  if (!entry || busy) return;
  busy = true;
  error = "";
  try {
    await controller.updateEntry(entry.id, draft);
    closeDialog();
  } finally {
    busy = false;
  }
}

async function deleteEntry() {
  if (!entry || busy) return;
  busy = true;
  error = "";
  try {
    await controller.deleteEntry(entry.id);
    closeDialog();
  } catch (cause) {
    error = cause instanceof Error ? cause.message : "Could not delete this entry. Try again.";
  } finally {
    busy = false;
  }
}
</script>

<Dialog
  bind:open
  onclose={closeDialog}
  title={editing ? "Edit Entry" : entry ? entryTitle(entry) : "Entry"}
  description={log
    ? editing
      ? `Update this entry in ${log.name}.`
      : `Entry in ${log.name}`
    : undefined}
  class="max-h-[90dvh] max-w-2xl overflow-hidden"
>
  {#if open && entry && log}
    {#if editing}
      <EntryForm
        logId={log.id}
        entryId={entry.id}
        timeZone={log.timeZone || browserTimeZone()}
        {fields}
        initialUpdatedAt={entry?.updatedAt}
        initialOccurredAt={entry.occurredAt}
        initialValues={entry.values}
        existingAttachments={controller.attachmentsById}
        {readAttachment}
        submitLabel="Save Changes"
        onsubmit={saveEntry}
        oncancel={() => {
          editing = false;
        }}
      />
    {:else}
      <div>
        <p class="text-xs font-medium text-muted-foreground">Date & Time</p>
        <p class="mt-1 text-sm font-medium">{formatInstant(log.timeZone, entry.occurredAt)}</p>
      </div>
      <EntryValues {entry} fields={controller.fields} attachments={controller.attachmentsById} {readAttachment} enlargeImages />
      <div class="flex flex-wrap justify-end gap-2 border-t pt-4">
        <Button variant="secondary" size="md" type="button" onclick={() => { editing = true; }}>
          <Pencil class="size-4" aria-hidden="true" />
          Edit
        </Button>
        <Button variant="danger" size="md" type="button" onclick={() => { confirmingDelete = true; }}>
          <Trash2 class="size-4" aria-hidden="true" />
          Delete
        </Button>
      </div>
    {/if}
  {/if}
</Dialog>

{#if entry && log}
  <ConfirmDialog
    bind:open={confirmingDelete}
    title="Delete this entry?"
    description={`${entryTitle(entry)} · ${formatInstant(log.timeZone, entry.occurredAt)}`}
    confirmLabel="Delete entry"
    {busy}
    onconfirm={() => void deleteEntry()}
    onclose={() => {
      error = "";
    }}
  >
    {#snippet details()}
      <p class="text-sm text-muted-foreground">Deleting removes this entry and its images.</p>
      {#if error}<Alert tone="danger">{error}</Alert>{/if}
    {/snippet}
  </ConfirmDialog>
{/if}
