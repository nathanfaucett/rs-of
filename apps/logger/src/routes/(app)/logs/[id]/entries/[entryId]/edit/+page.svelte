<script lang="ts">
import ArrowLeft from "@lucide/svelte/icons/arrow-left";
import { Alert, Card, Page, PageHeader } from "@ofsdk/ui";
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

<svelte:head><title>Edit Entry | Logger</title></svelte:head>

<Page width="wide">
  <div class="mx-auto flex w-full max-w-4xl flex-col gap-6">
    {#if controller?.history && entry}
      {@const log = mustLog()}
      <a class="inline-flex items-center gap-2 self-start rounded-md text-sm text-muted-foreground transition-colors hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring" href={resolve(`/logs/${log.id}`)}>
        <ArrowLeft class="size-4" aria-hidden="true" />
        Back to {log.name}
      </a>
      <PageHeader title="Edit Entry" description={`Update this entry in ${log.name}.`} />
      <Card>
        <EntryForm
          logId={log.id}
          entryId={entry.id}
          timeZone={log.timeZone}
          fields={controller.activeFields}
          initialOccurredAt={entry.occurredAt}
          initialValues={entry.values}
          existingAttachments={controller.attachmentsById}
          {readAttachment}
          submitLabel="Save Changes"
          onsubmit={save}
          oncancel={() => goto(resolve(`/logs/${log.id}`))}
        />
      </Card>
    {:else if controller?.history}
      <Alert tone="danger">Entry not found. Return to the log and choose another entry.</Alert>
    {:else}
      <p class="py-16 text-center text-sm text-muted-foreground" role="status">Loading entry…</p>
    {/if}
  </div>
</Page>
