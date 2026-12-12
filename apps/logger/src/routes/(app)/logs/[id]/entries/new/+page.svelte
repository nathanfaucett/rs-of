<script lang="ts">
import { Page, PageHeader } from "@ofsdk/ui";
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

<svelte:head><title>New entry | Logger</title></svelte:head>

<div class="flex min-h-screen justify-center p-6">
  <Page width="narrow">
    {#if controller?.history}
      {@const log = mustLog()}
      <PageHeader title="New entry" description={`In ${log.name}`} />
      <EntryForm
        logId={log.id}
        entryId={null}
        timeZone={log.timeZone || browserTimeZone()}
        fields={controller.activeFields}
        initialOccurredAt={new Date().toISOString()}
        initialValues={{}}
        existingAttachments={new Map()}
        {readAttachment}
        submitLabel="Save entry"
        onsubmit={save}
        oncancel={() => goto(resolve(`/logs/${log.id}`))}
      />
    {:else}
      <p role="status">Loading…</p>
    {/if}
  </Page>
</div>
