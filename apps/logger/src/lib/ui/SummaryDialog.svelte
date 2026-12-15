<script lang="ts">
/**
 * Read, edit, and delete view of one Summary, opened over the Log history.
 * The same dialog mints a new Summary into a group, so creating and reading a
 * Summary follow the same pattern as an Entry.
 */
import Pencil from "@lucide/svelte/icons/pencil";
import Trash2 from "@lucide/svelte/icons/trash-2";
import { Alert, Button, ConfirmDialog, Dialog, FormField, Input, Textarea } from "@ofsdk/ui";
import { untrack } from "svelte";
import { browserTimeZone, formatInstant, type Summary } from "$lib/domain";
import type { LogController } from "$lib/state/logger.svelte";
import { instantToLocalInput, localInputToInstant } from "$lib/ui/datetime";

let {
  open = $bindable(false),
  controller,
  summary = null,
  createAt = null,
}: {
  open?: boolean;
  controller: LogController;
  /** Existing Summary to read or edit; null when creating one. */
  summary?: Summary | null;
  /** Instant a new Summary starts at; the group's first instant. */
  createAt?: string | null;
} = $props();

const log = $derived(controller.log);

/** view reads the record; edit edits it (or mints a new one when creating). */
let editing = $state(false);
let occurredAt = $state("");
let text = $state("");
let confirmingDelete = $state(false);
let busy = $state(false);
let error = $state("");

const creating = $derived(!summary);

/** Seed the form whenever the dialog opens for a different record or creation. */
$effect(() => {
  if (!open) return;
  const summaryId = summary?.id;
  void summaryId;
  untrack(() => {
    error = "";
    confirmingDelete = false;
    if (summary) {
      resetDraft();
      editing = false;
    } else {
      occurredAt = instantToLocalInput(log?.timeZone ?? browserTimeZone(), createAt ?? new Date().toISOString());
      text = "";
      editing = true;
    }
  });
});

function resetDraft() {
  if (!summary) return;
  occurredAt = instantToLocalInput(log?.timeZone ?? browserTimeZone(), summary.occurredAt);
  text = summary.text;
}

function closeDialog() {
  open = false;
  editing = false;
  confirmingDelete = false;
  error = "";
}

function timeZone(): string {
  return log?.timeZone ?? browserTimeZone();
}

async function save() {
  if (!log || busy) return;
  error = "";
  const occurred =
    summary && occurredAt === instantToLocalInput(timeZone(), summary.occurredAt)
      ? summary.occurredAt
      : localInputToInstant(timeZone(), occurredAt);
  if (!occurred) {
    error = "Enter a valid date and time.";
    return;
  }
  if (!text.trim()) {
    error = "Enter the summary text.";
    return;
  }
  busy = true;
  try {
    if (summary) {
      await controller.updateSummary(summary.id, { occurredAt: occurred, text: text.trim() });
    } else {
      await controller.createSummary({ occurredAt: occurred, text: text.trim() });
    }
    closeDialog();
  } catch (cause) {
    error = cause instanceof Error ? cause.message : "Could not save this summary. Try again.";
  } finally {
    busy = false;
  }
}

async function deleteSummary() {
  if (!summary || busy) return;
  busy = true;
  error = "";
  try {
    await controller.deleteSummary(summary.id);
    closeDialog();
  } catch (cause) {
    error = cause instanceof Error ? cause.message : "Could not delete this summary. Try again.";
  } finally {
    busy = false;
  }
}

const summaryLabel = $derived(summary ? `Summary · ${formatInstant(timeZone(), summary.occurredAt)}` : "New Summary");
</script>

<Dialog
  bind:open
  onclose={closeDialog}
  title={creating ? "New Summary" : editing ? "Edit Summary" : "Summary"}
  description={log
    ? creating
      ? `Add a note to history in ${log.name}.`
      : `Summary in ${log.name}`
    : undefined}
  class="max-h-[90dvh] max-w-2xl overflow-hidden"
>
  {#if open && log}
    {#if editing}
      <form
        class="flex flex-col gap-4"
        onsubmit={(event) => {
          event.preventDefault();
          void save();
        }}
      >
        {#if error}<Alert tone="danger">{error}</Alert>{/if}
        <FormField id="summary-occurred" label="Summary Time" required>
          {#snippet children(control)}
            <Input {...control} name="summary-occurred" autocomplete="off" bind:value={occurredAt} type="datetime-local" required disabled={busy} />
          {/snippet}
        </FormField>
        <FormField id="summary-text" label="Summary" required>
          {#snippet children(control)}
            <Textarea {...control} name="summary" autocomplete="off" bind:value={text} rows={4} required disabled={busy} />
          {/snippet}
        </FormField>
        <div class="flex flex-wrap justify-end gap-2 border-t pt-4">
          {#if !creating}
            <Button variant="secondary" size="md" type="button" disabled={busy} onclick={() => { resetDraft(); editing = false; error = ""; }}>Cancel</Button>
          {/if}
          <Button variant="primary" size="md" type="submit" disabled={busy}>{busy ? "Saving…" : "Save Summary"}</Button>
        </div>
      </form>
    {:else if summary}
      <div>
        <p class="text-xs font-medium text-muted-foreground">Summary Time</p>
        <p class="mt-1 text-sm font-medium">{formatInstant(timeZone(), summary.occurredAt)}</p>
      </div>
      <p class="whitespace-pre-wrap break-words text-sm leading-6">{summary.text}</p>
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

{#if summary && log}
  <ConfirmDialog
    bind:open={confirmingDelete}
    title="Delete this summary?"
    description={summaryLabel}
    confirmLabel="Delete summary"
    {busy}
    onconfirm={() => void deleteSummary()}
    onclose={() => {
      error = "";
    }}
  >
    {#snippet details()}
      <p class="text-sm text-muted-foreground">Deleting removes this summary from the history.</p>
      {#if error}<Alert tone="danger">{error}</Alert>{/if}
    {/snippet}
  </ConfirmDialog>
{/if}
