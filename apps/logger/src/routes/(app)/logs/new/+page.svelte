<script lang="ts">
import ArrowLeft from "@lucide/svelte/icons/arrow-left";
import BookOpen from "@lucide/svelte/icons/book-open";
import ClipboardList from "@lucide/svelte/icons/clipboard-list";
import FilePlus2 from "@lucide/svelte/icons/file-plus-2";
import Footprints from "@lucide/svelte/icons/footprints";
import Plus from "@lucide/svelte/icons/plus";
import Users from "@lucide/svelte/icons/users";
import Utensils from "@lucide/svelte/icons/utensils";
import { Alert, Button, Card, FormField, Input, Page, PageHeader } from "@ofsdk/ui";
import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { browserTimeZone } from "$lib/domain";
import { loggerState, templates } from "$lib/state/logger.svelte";

let blankName = $state("");
let error = $state("");
let busy = $state(false);
let creating = $state("");

async function createFromTemplate(templateId: string) {
  if (busy) return;
  busy = true;
  creating = templateId;
  error = "";
  try {
    const log = await loggerState.createLogFromTemplate(templateId);
    await goto(resolve(`/logs/${log.id}`));
  } catch (cause) {
    error = cause instanceof Error ? cause.message : "Could not create this log. Try again.";
  } finally {
    busy = false;
    creating = "";
  }
}

async function createBlank() {
  if (busy) return;
  if (!blankName.trim()) {
    error = "Enter a name for your blank log.";
    return;
  }
  busy = true;
  creating = "blank";
  error = "";
  try {
    const log = await loggerState.createBlankLog(blankName);
    blankName = "";
    await goto(resolve(`/logs/${log.id}`));
  } catch (cause) {
    error = cause instanceof Error ? cause.message : "Could not create the log. Try again.";
  } finally {
    busy = false;
    creating = "";
  }
}
</script>

<svelte:head><title>New Log | Logger</title></svelte:head>

<Page width="wide">
  <div class="mx-auto flex w-full max-w-4xl flex-col gap-6">
  <a class="inline-flex items-center gap-2 rounded-md text-sm text-muted-foreground transition-colors hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring" href={resolve("/")}>
    <ArrowLeft class="size-4" aria-hidden="true" />
    Back to Logs
  </a>
  <PageHeader title="Create a Log" description="Choose a template with fields ready to use, or start with a blank log." />

  {#if error}<Alert tone="danger">{error}</Alert>{/if}

  <section aria-labelledby="template-heading">
    <div class="mb-4">
      <h2 id="template-heading" class="text-base font-semibold">Choose a Template</h2>
      <p class="mt-1 text-sm text-muted-foreground">Templates set up fields and optional reminder times. You can change them later.</p>
    </div>
    <div class="grid gap-4 sm:grid-cols-2 xl:grid-cols-3">
      {#each templates as template (template.id)}
        {@const preview = template.build(new Date().toISOString(), browserTimeZone())}
        <Button variant="outline" size="md" class="h-auto min-h-52 flex-col items-start justify-start gap-3 whitespace-normal rounded-xl p-5 text-left shadow-sm hover:border-primary/40 hover:bg-primary/5" type="button" disabled={busy} onclick={() => void createFromTemplate(template.id)}>
          <span class="flex size-10 items-center justify-center rounded-lg bg-primary/10 text-primary">
            {#if template.id === "diary"}<BookOpen class="size-5" aria-hidden="true" />
            {:else if template.id === "meals"}<Utensils class="size-5" aria-hidden="true" />
            {:else if template.id === "walks"}<Footprints class="size-5" aria-hidden="true" />
            {:else if template.id === "kid-counts"}<Users class="size-5" aria-hidden="true" />
            {:else}<ClipboardList class="size-5" aria-hidden="true" />{/if}
          </span>
          <span class="text-base font-semibold">{template.name}</span>
          <span class="text-sm font-normal leading-5 text-muted-foreground">{template.description}</span>
          <span class="mt-auto flex flex-wrap gap-1.5 pt-2">
            {#each preview.fields.slice(0, 3) as field (field.label)}
              <span class="rounded-md bg-muted px-2 py-1 text-xs font-normal text-muted-foreground">{field.label}</span>
            {/each}
          </span>
          <span class="text-xs font-medium text-primary">{creating === template.id ? "Creating…" : "Use template"}</span>
        </Button>
      {/each}
    </div>
  </section>

  <div class="max-w-2xl">
    <Card title="Start From Scratch" description="Create an empty log, then add only the fields you need.">
      <form class="flex flex-col gap-4" onsubmit={(event) => { event.preventDefault(); void createBlank(); }}>
        <FormField id="blank-name" label="Log Name" required>
          {#snippet children(control)}
            <Input {...control} name="log-name" autocomplete="off" bind:value={blankName} type="text" placeholder="e.g., Symptoms…" disabled={busy} />
          {/snippet}
        </FormField>
        <div>
          <Button variant="primary" size="md" type="submit" disabled={busy}>
            {#if creating === "blank"}<FilePlus2 class="size-4 animate-pulse" aria-hidden="true" />Creating…
            {:else}<Plus class="size-4" aria-hidden="true" />Create Blank Log{/if}
          </Button>
        </div>
      </form>
    </Card>
  </div>
  </div>
</Page>
