<script lang="ts">
/**
 * Create-log dialog over the Logs list. Two states: a compact template list,
 * and a blank-log form one tap away from the list. Creating a Log navigates to
 * its history either way. The dialog header stays fixed while the body scrolls.
 */
import ArrowLeft from "@lucide/svelte/icons/arrow-left";
import Baby from "@lucide/svelte/icons/baby";
import BookOpen from "@lucide/svelte/icons/book-open";
import ChevronRight from "@lucide/svelte/icons/chevron-right";
import ClipboardList from "@lucide/svelte/icons/clipboard-list";
import FilePlus2 from "@lucide/svelte/icons/file-plus-2";
import Footprints from "@lucide/svelte/icons/footprints";
import Plus from "@lucide/svelte/icons/plus";
import Utensils from "@lucide/svelte/icons/utensils";
import { Alert, Button, Dialog, FormField, Input, Select } from "@ofsdk/ui";
import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { browserTimeZone, type TemplateConfiguration, type TemplateDefinition } from "$lib/domain";
import { loggerState, templates } from "$lib/state/logger.svelte";

let { open = $bindable(false) }: { open?: boolean } = $props();

let mode = $state<"templates" | "configure" | "blank">("templates");
let blankName = $state("");
let configuredTemplate = $state<TemplateDefinition | undefined>(undefined);
let configuration = $state<TemplateConfiguration>({});
const configuredPreview = $derived(
  configuredTemplate?.build(new Date().toISOString(), browserTimeZone(), configuration)
);
let error = $state("");
let busy = $state(false);
let creating = $state("");

const templateIcons: Record<string, typeof BookOpen> = {
  diary: BookOpen,
  meals: Utensils,
  walks: Footprints,
  "kick-counts": Baby,
};

function chooseIcon(id: string) {
  return templateIcons[id] ?? ClipboardList;
}

function showTemplates() {
  mode = "templates";
  configuredTemplate = undefined;
  configuration = {};
  error = "";
}

function reset() {
  showTemplates();
  blankName = "";
  creating = "";
}

function chooseTemplate(template: TemplateDefinition) {
  if (!template.configuration?.length) {
    void createFromTemplate(template.id);
    return;
  }
  configuredTemplate = template;
  configuration = Object.fromEntries(
    template.configuration.map((choice) => [choice.id, choice.defaultOptionId])
  );
  mode = "configure";
  error = "";
}

async function createFromTemplate(
  templateId: string,
  selectedConfiguration?: TemplateConfiguration
) {
  if (busy) return;
  busy = true;
  creating = templateId;
  error = "";
  try {
    const log = await loggerState.createLogFromTemplate(templateId, selectedConfiguration);
    open = false;
    reset();
    await goto(resolve(`/logs/${log.id}`));
  } catch (cause) {
    error = cause instanceof Error ? cause.message : "Could not create this log. Try again.";
  } finally {
    busy = false;
    creating = "";
  }
}

function createConfigured() {
  if (!configuredTemplate) return;
  void createFromTemplate(configuredTemplate.id, configuration);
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
    open = false;
    reset();
    await goto(resolve(`/logs/${log.id}`));
  } catch (cause) {
    error = cause instanceof Error ? cause.message : "Could not create the log. Try again.";
  } finally {
    busy = false;
    creating = "";
  }
}
</script>

<Dialog
  bind:open
  onclose={reset}
  title="Create a Log"
  description={mode === "templates"
    ? "Choose a template with fields ready to use, or start with a blank log."
    : mode === "configure"
      ? "Choose the configuration and review the fields before creating your log."
      : "Name your log. You can add fields after it is created."}
  class="max-h-[90dvh] max-w-lg overflow-hidden"
>
  {#if open}
    {#if error}<Alert tone="danger">{error}</Alert>{/if}

    {#if mode === "templates"}
      <ul class="flex flex-col gap-0.5 sm:gap-1">
        {#each templates as template (template.id)}
          {@const preview = template.build(new Date().toISOString(), browserTimeZone())}
          {@const Icon = chooseIcon(template.id)}
          <li>
            <button
              type="button"
              class="flex w-full items-center gap-3 rounded-xl border bg-card p-1 sm:p-3 text-left shadow-sm transition-colors hover:border-primary/40 hover:bg-primary/5 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-60"
              disabled={busy}
              onclick={() => chooseTemplate(template)}
            >
              <span class="flex size-10 shrink-0 items-center justify-center rounded-lg bg-primary/10 text-primary">
                <Icon class="size-5" aria-hidden="true" />
              </span>
              <span class="min-w-0 flex-1">
                <span class="block text-sm font-semibold">{template.name}</span>
                <span class="block text-xs leading-4 text-muted-foreground">{template.description}</span>
                <span class="mt-0 flex flex-wrap gap-1 sm:mt-0.5">
                  {#each preview.fields.slice(0, 4) as field (field.label)}
                    <span class="rounded-md bg-muted px-1.5 py-0.5 text-[11px] leading-4 text-muted-foreground">{field.label}</span>
                  {/each}
                  {#if preview.fields.length > 4}
                    <span class="rounded-md bg-muted px-1.5 py-0.5 text-[11px] leading-4 text-muted-foreground">+{preview.fields.length - 4} more</span>
                  {/if}
                </span>
              </span>
              <ChevronRight class="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
              <span class="sr-only">{creating === template.id ? "Creating…" : `Use ${template.name} template`}</span>
            </button>
          </li>
        {/each}
      </ul>
      <button
        type="button"
        class="flex w-full items-center gap-3 rounded-xl border border-dashed p-1 sm:p-3 text-left transition-colors hover:border-primary/40 hover:bg-primary/5 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
        onclick={() => { mode = "blank"; configuredTemplate = undefined; configuration = {}; error = ""; }}
      >
        <span class="flex size-10 shrink-0 items-center justify-center rounded-lg bg-muted text-muted-foreground">
          <FilePlus2 class="size-5" aria-hidden="true" />
        </span>
        <span class="min-w-0 flex-1">
          <span class="block text-sm font-semibold">Start from blank</span>
          <span class="mt-0.5 block text-xs leading-5 text-muted-foreground">Create an empty log, then add only the fields you need.</span>
        </span>
        <ChevronRight class="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
      </button>
    {:else if mode === "configure" && configuredTemplate && configuredPreview}
      <form class="flex flex-col gap-4" onsubmit={(event) => { event.preventDefault(); createConfigured(); }}>
        <button type="button" class="inline-flex w-fit items-center gap-1.5 rounded-md text-sm font-medium text-muted-foreground transition-colors hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring" onclick={showTemplates} disabled={busy}>
          <ArrowLeft class="size-4" aria-hidden="true" />
          All templates
        </button>
        {#each configuredTemplate.configuration ?? [] as choice (choice.id)}
          <FormField id="template-configuration-{choice.id}" label={choice.label} required>
            {#snippet children(control)}
              <Select {...control} name={choice.id} value={configuration[choice.id] ?? choice.defaultOptionId} disabled={busy}
                onchange={(event) => { configuration = { ...configuration, [choice.id]: event.currentTarget.value }; }}>
                {#each choice.options as option (option.id)}
                  <option value={option.id}>{option.label}</option>
                {/each}
              </Select>
            {/snippet}
          </FormField>
        {/each}
        <section aria-label="Field preview">
          <h3 class="text-sm font-semibold">Fields</h3>
          <ul class="mt-2 flex flex-wrap gap-1">
            {#each configuredPreview.fields as field (field.label)}
              <li class="rounded-md bg-muted px-1.5 py-0.5 text-xs leading-4 text-muted-foreground">{field.label}</li>
            {/each}
          </ul>
        </section>
        <div>
          <Button variant="primary" size="md" type="submit" disabled={busy}>
            {#if creating === configuredTemplate.id}<Plus class="size-4 animate-pulse" aria-hidden="true" />Creating…
            {:else}<Plus class="size-4" aria-hidden="true" />Create {configuredPreview.log.name}{/if}
          </Button>
        </div>
      </form>
    {:else}
      <form class="flex flex-col gap-4" onsubmit={(event) => { event.preventDefault(); void createBlank(); }}>
        <button type="button" class="inline-flex w-fit items-center gap-1.5 rounded-md text-sm font-medium text-muted-foreground transition-colors hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring" onclick={showTemplates}>
          <ArrowLeft class="size-4" aria-hidden="true" />
          All templates
        </button>
        <FormField id="blank-name" label="Log Name" required>
          {#snippet children(control)}
            <Input {...control} name="log-name" autocomplete="off" bind:value={blankName} type="text" placeholder="e.g., Symptoms…" disabled={busy} />
          {/snippet}
        </FormField>
        <div>
          <Button variant="primary" size="md" type="submit" disabled={busy}>
            {#if creating === "blank"}<Plus class="size-4 animate-pulse" aria-hidden="true" />Creating…
            {:else}<Plus class="size-4" aria-hidden="true" />Create Blank Log{/if}
          </Button>
        </div>
      </form>
    {/if}
  {/if}
</Dialog>
