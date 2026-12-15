<script lang="ts">
/**
 * Read view of one Entry, opened over the Log history. Selecting a tile or a card
 * opens it, so a record never needs its editor to be read. The history stays
 * visible behind it, the way it does for the Entry editor.
 */
import { Dialog } from "@ofsdk/ui";
import { type Entry, formatInstant, timeLabelFor } from "$lib/domain";
import type { LogController } from "$lib/state/logger.svelte";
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
  return formatInstant(timeZone ?? "UTC", entry.occurredAt);
}
</script>

<Dialog
  bind:open
  title={entry ? entryTitle(entry) : "Entry"}
  description={log ? `Entry in ${log.name}` : undefined}
  class="max-h-[90dvh] max-w-2xl overflow-y-auto"
>
  {#if open && entry && log}
    <div>
      <p class="text-xs font-medium text-muted-foreground">Date & Time</p>
      <p class="mt-1 text-sm font-medium">{formatInstant(log.timeZone, entry.occurredAt)}</p>
    </div>
    <EntryValues {entry} {fields} attachments={controller.attachmentsById} {readAttachment} />
  {/if}
</Dialog>
