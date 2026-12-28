<script lang="ts">
/**
 * Entry form in a dialog over the Log history. Create and edit share the
 * EntryForm and stay in the history, so the record and its day card never leave
 * the screen. On success the dialog closes and the history refreshes behind it.
 */
import { Alert, Dialog } from "@ofsdk/ui";
import { browserTimeZone, type Entry } from "$lib/domain";
import type { LogController } from "$lib/state/logger.svelte";
import type { EntryDraft } from "$lib/store/logger";
import EntryForm from "./EntryForm.svelte";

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
const description = $derived(
  log ? (entry ? `Update this entry in ${log.name}.` : `Add an entry to ${log.name}.`) : undefined
);
let busy = $state(false);
let error = $state("");

function closeDialog() {
  open = false;
}

async function save(draft: EntryDraft) {
  if (!controller.log || busy) return;
  busy = true;
  error = "";
  try {
    if (entry) await controller.updateEntry(entry.id, draft);
    else await controller.createEntry(draft);
    closeDialog();
  } catch (cause) {
    error = cause instanceof Error ? cause.message : "Could not save this Entry. Try again.";
  } finally {
    busy = false;
  }
}
</script>

<Dialog
  bind:open
  title={entry ? "Edit Entry" : "New Entry"}
  {description}
  class="max-h-[90dvh] max-w-2xl overflow-hidden"
>
  {#if open}
    {#if log}
      {#if error}<Alert tone="danger">{error}</Alert>{/if}
      <EntryForm
        logId={log.id}
        entryId={entry?.id ?? null}
        timeZone={log.timeZone || browserTimeZone()}
        fields={controller.activeFields}
        initialUpdatedAt={entry?.updatedAt}
        initialOccurredAt={entry?.occurredAt ?? new Date().toISOString()}
        initialValues={entry?.values ?? {}}
        existingAttachments={controller.attachmentsById}
        readAttachment={(id) => controller.readAttachment(id)}
        submitLabel={entry ? "Save Changes" : "Save Entry"}
        onsubmit={save}
        oncancel={closeDialog}
      />
    {/if}
  {/if}
</Dialog>
