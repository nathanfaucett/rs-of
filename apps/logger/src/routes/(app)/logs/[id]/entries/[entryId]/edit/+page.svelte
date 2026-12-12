<script lang="ts">
import { Alert, Page, PageHeader } from "@ofsdk/ui";
import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { page } from "$app/state";
import { LogController } from "$lib/state/logger.svelte";
import type { EntryDraft } from "$lib/store/logger";
import EntryForm from "$lib/ui/EntryForm.svelte";

let controller = $state<LogController | undefined>(undefined);

function mustLog() {
  const log = controller?.log;
  if (!log) throw new Error("Log is not loaded.");
  return log;
}

function readAttachment(id: string) {
  if (!controller) return Promise.resolve(undefined);
  return controller.readAttachment(id);
}

$effect(() => {
  const id = page.params.id ?? "";
  const next = new LogController(id);
  controller = next;
  void next.start();
  return () => next.stop();
});

const entry = $derived(controller?.entriesById.get(page.params.entryId ?? ""));

async function save(draft: EntryDraft) {
  if (!controller?.log || !entry) return;
  await controller.updateEntry(entry.id, draft);
  await goto(resolve(`/logs/${controller.log.id}`));
}
</script>

<svelte:head><title>Edit entry | Logger</title></svelte:head>

<div class="flex min-h-screen justify-center p-6">
  <Page width="narrow">
    {#if controller?.history && entry}
      {@const log = mustLog()}
      <PageHeader title="Edit entry" description={`In ${log.name}`} />
      <EntryForm
        logId={log.id}
        entryId={entry.id}
        timeZone={log.timeZone}
        fields={controller.activeFields}
        initialOccurredAt={entry.occurredAt}
        initialValues={entry.values}
        existingAttachments={controller.attachmentsById}
        {readAttachment}
        submitLabel="Save changes"
        onsubmit={save}
        oncancel={() => goto(resolve(`/logs/${log.id}`))}
      />
    {:else if controller?.history}
      <Alert tone="danger">Entry not found.</Alert>
    {:else}
      <p role="status">Loading…</p>
    {/if}
  </Page>
</div>
