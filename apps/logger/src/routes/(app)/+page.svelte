<script lang="ts">
import ChevronRight from "@lucide/svelte/icons/chevron-right";
import Notebook from "@lucide/svelte/icons/notebook";
import Plus from "@lucide/svelte/icons/plus";
import { Alert, Button, Page, PageHeader } from "@ofsdk/ui";
import { resolve } from "$app/paths";
import { createLogDialog } from "$lib/state/create-log-dialog.svelte";
import { loggerState } from "$lib/state/logger.svelte";

const createdFormatter = new Intl.DateTimeFormat(undefined, {
  month: "short",
  day: "numeric",
  year: "numeric",
});

function createdLabel(instant: string) {
  return createdFormatter.format(new Date(instant));
}
</script>

<svelte:head><title>Your Logs | Logger</title></svelte:head>

<Page width="wide">
  <div class="mx-auto flex w-full max-w-4xl flex-col gap-6">
  <PageHeader title="Your Logs" description="Keep track of daily life. Everything works offline.">
    {#snippet actions()}
      <Button variant="primary" size="md" type="button" onclick={() => createLogDialog.show()}>
        <Plus class="size-4" aria-hidden="true" />
        Create Log
      </Button>
    {/snippet}
  </PageHeader>

  {#if loggerState.error}
    <Alert tone="danger">{loggerState.error} Reload Logger to try again.</Alert>
  {:else if !loggerState.ready}
    <p class="py-16 text-center text-sm text-muted-foreground" role="status">Loading your logs…</p>
  {:else if loggerState.logs.length === 0}
    <section class="flex flex-col items-center rounded-2xl border border-dashed bg-card px-6 py-16 text-center">
      <span class="flex size-14 items-center justify-center rounded-2xl bg-primary/10 text-primary">
        <Notebook class="size-7" aria-hidden="true" />
      </span>
      <h2 class="mt-5 text-xl font-semibold tracking-tight text-balance">Start Your First Log</h2>
      <p class="mt-2 max-w-md text-sm leading-6 text-muted-foreground text-pretty">
        Choose a ready-made template for diaries, meals, walks, and more. You can also build a custom log.
      </p>
      <Button variant="primary" size="md" class="mt-6" type="button" onclick={() => createLogDialog.show()}>
        <Plus class="size-4" aria-hidden="true" />
        Create Your First Log
      </Button>
      <p class="mt-4 text-xs text-muted-foreground">No account needed. Your data stays on this device.</p>
    </section>
  {:else}
    <ul class="grid gap-4 sm:grid-cols-2 xl:grid-cols-3">
      {#each loggerState.logs as log (log.id)}
        <li>
          <a class="group flex min-h-36 flex-col rounded-xl border bg-card p-5 shadow-sm transition-colors hover:border-primary/40 hover:bg-primary/5 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring" href={resolve(`/logs/${log.id}`)}>
            <div class="flex items-start justify-between gap-3">
              <span class="flex size-10 items-center justify-center rounded-lg bg-primary/10 text-primary">
                <Notebook class="size-5" aria-hidden="true" />
              </span>
              <ChevronRight class="size-5 text-muted-foreground transition-transform group-hover:translate-x-0.5 group-hover:text-primary" aria-hidden="true" />
            </div>
            <span class="mt-4 break-words text-base font-semibold">{log.name}</span>
            <span class="mt-1 text-xs text-muted-foreground">Created {createdLabel(log.createdAt)}</span>
          </a>
        </li>
      {/each}
    </ul>
  {/if}
  </div>
</Page>
