<script lang="ts">
import ArrowLeft from "@lucide/svelte/icons/arrow-left";
import { Card, Page, PageHeader } from "@ofsdk/ui";
import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { page } from "$app/state";
import { browserTimeZone } from "$lib/domain";
import { LogController } from "$lib/state/logger.svelte";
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

async function save(draft: Parameters<LogController["createEntry"]>[0]) {
  if (!controller?.log) return;
  await controller.createEntry(draft);
  await goto(resolve(`/logs/${controller.log.id}`));
}
</script>

<svelte:head><title>New Entry | Logger</title></svelte:head>

<Page width="wide">
  <div class="mx-auto flex w-full max-w-4xl flex-col gap-6">
    {#if controller?.history}
      {@const log = mustLog()}
      <a class="inline-flex items-center gap-2 self-start rounded-md text-sm text-muted-foreground transition-colors hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring" href={resolve(`/logs/${log.id}`)}>
        <ArrowLeft class="size-4" aria-hidden="true" />
        Back to {log.name}
      </a>
      <PageHeader title="New Entry" description={`Add an entry to ${log.name}.`} />
      <Card>
        <EntryForm
          logId={log.id}
          entryId={null}
          timeZone={log.timeZone || browserTimeZone()}
          fields={controller.activeFields}
          initialOccurredAt={new Date().toISOString()}
          initialValues={{}}
          existingAttachments={new Map()}
          {readAttachment}
          submitLabel="Save Entry"
          onsubmit={save}
          oncancel={() => goto(resolve(`/logs/${log.id}`))}
        />
      </Card>
    {:else}
      <p class="py-16 text-center text-sm text-muted-foreground" role="status">Loading entry form…</p>
    {/if}
  </div>
</Page>
