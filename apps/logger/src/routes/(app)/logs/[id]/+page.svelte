<script lang="ts">
import { Alert, Button, Card, FormField, Input, Page, PageHeader, Select, Textarea } from "@ofsdk/ui";
import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { page } from "$app/state";
import {
  type EntryValue,
  type Field as FieldDef,
  formatInstant,
  type Grouping,
  type Summary,
  unitLabel,
} from "$lib/domain";
import { reminderService } from "$lib/reminders/reminder-service.svelte";
import { LogController } from "$lib/state/logger.svelte";
import AttachmentImage from "$lib/ui/AttachmentImage.svelte";
import { instantToLocalInput, localInputToInstant } from "$lib/ui/datetime";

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

const groupingOptions: { value: Grouping; label: string }[] = [
  { value: "none", label: "No grouping" },
  { value: "day", label: "By day" },
  { value: "week", label: "By week" },
  { value: "month", label: "By month" },
];

function onGroupingChange(event: Event) {
  if (!controller?.log) return;
  const value = (event.currentTarget as HTMLSelectElement).value as Grouping;
  controller.groupingOverride = value === controller.log.history.grouping ? undefined : value;
}

let confirmingDelete = $state<string | undefined>(undefined);
let confirmingSummaryDelete = $state<string | undefined>(undefined);

async function deleteEntry(entryId: string) {
  if (!controller) return;
  try {
    await controller.deleteEntry(entryId);
    confirmingDelete = undefined;
  } catch (cause) {
    alert(cause instanceof Error ? cause.message : "Could not delete this Entry.");
  }
}

async function deleteSummary(summaryId: string) {
  if (!controller) return;
  try {
    await controller.deleteSummary(summaryId);
    confirmingSummaryDelete = undefined;
  } catch (cause) {
    alert(cause instanceof Error ? cause.message : "Could not delete this Summary.");
  }
}

let summaryOccurred = $state("");
let summaryText = $state("");
let summaryError = $state("");
let showSummaryForm = $state(false);

let editingSummary = $state.raw<Summary | undefined>(undefined);

function openSummaryForm(summary?: Summary) {
  editingSummary = summary;
  summaryOccurred = instantToLocalInput(mustLog().timeZone, summary?.occurredAt ?? new Date().toISOString());
  summaryText = summary?.text ?? "";
  summaryError = "";
  showSummaryForm = true;
}

async function saveSummary() {
  if (!controller?.log) return;
  summaryError = "";
  const { timeZone } = controller.log;
  const occurredAt = editingSummary && summaryOccurred === instantToLocalInput(timeZone, editingSummary.occurredAt)
    ? editingSummary.occurredAt
    : localInputToInstant(timeZone, summaryOccurred);
  if (!occurredAt) {
    summaryError = "Enter a valid date and time.";
    return;
  }
  try {
    const draft = { occurredAt, text: summaryText };
    if (editingSummary) {
      await controller.updateSummary(editingSummary.id, draft);
    } else {
      await controller.createSummary(draft);
    }
    showSummaryForm = false;
  } catch (cause) {
    summaryError = cause instanceof Error ? cause.message : "Could not save this Summary.";
  }
}

function optionLabel(field: FieldDef, optionId: string): string {
  if (field.config.kind !== "singleSelect" && field.config.kind !== "multiSelect") return optionId;
  return field.config.options.find((option) => option.id === optionId)?.label ?? optionId;
}

function renderValue(field: FieldDef | undefined, value: EntryValue | undefined): string {
  if (!value) return "";
  switch (value.kind) {
    case "shortText":
    case "multilineText":
      return value.text;
    case "number":
      return `${value.amount}${field ? ` ${unitLabel(field, value.unitId) ?? ""}` : ""}`.trim();
    case "boolean":
      return value.value ? "Yes" : "No";
    case "singleSelect":
      return field ? optionLabel(field, value.optionId) : value.optionId;
    case "multiSelect":
      return value.optionIds.map((id) => (field ? optionLabel(field, id) : id)).join(", ");
    case "date":
      return value.date;
    case "time":
      return value.time;
    case "dateTime":
      return value.instant;
    case "image":
      return "";
  }
}
</script>

<svelte:head><title>{controller?.log?.name ?? "Log"} | Logger</title></svelte:head>

<div class="flex min-h-screen justify-center p-6">
  <Page width="narrow">
    {#if controller?.error}
      <Alert tone="danger">{controller.error}</Alert>
    {:else if controller?.history}
      {@const log = mustLog()}
      {@const nextReminder = reminderService.nextByLogId[log.id]}
      <PageHeader
        title={log.name}
        description={log.schedule?.enabled
          ? (nextReminder ? `Next reminder: ${formatInstant(log.timeZone, nextReminder)}` : "Reminder schedule enabled; no future occurrence.")
          : "History is ordered by occurrence time."}
      >
        {#snippet actions()}
          <Button variant="ghost" size="md" type="button" onclick={() => goto(resolve("/"))}>All logs</Button>
          <Button variant="secondary" size="md" type="button" onclick={() => goto(resolve(`/logs/${log.id}/settings`))}>Settings</Button>
          <Button variant="primary" size="md" type="button" onclick={() => goto(resolve(`/logs/${log.id}/entries/new`))}>Add entry</Button>
        {/snippet}
      </PageHeader>

      <div class="mt-4 flex flex-wrap items-end gap-2">
        <FormField id="grouping" label="Grouping">
          {#snippet children(control)}
            <Select
              {...control}
              value={controller?.groupingOverride ?? log.history.grouping}
              onchange={onGroupingChange}
              aria-label="History grouping"
            >
              {#each groupingOptions as option (option.value)}
                <option value={option.value}>{option.label}{option.value === log.history.grouping ? " (default)" : ""}</option>
              {/each}
            </Select>
          {/snippet}
        </FormField>
        <Button variant="secondary" size="md" type="button" disabled={showSummaryForm} onclick={() => openSummaryForm()}>Add summary</Button>
      </div>

      {#snippet summaryForm()}
          <form class="flex flex-col gap-3" onsubmit={(event) => { event.preventDefault(); void saveSummary(); }}>
            {#if summaryError}<Alert tone="danger">{summaryError}</Alert>{/if}
            <FormField id="summary-occurred" label="Summary time" required>
              {#snippet children(control)}
                <Input {...control} bind:value={summaryOccurred} type="datetime-local" required />
              {/snippet}
            </FormField>
            <FormField id="summary-text" label="Summary" required>
              {#snippet children(control)}
                <Textarea {...control} bind:value={summaryText} rows={3} required />
              {/snippet}
            </FormField>
            <div class="flex gap-2">
              <Button variant="primary" size="md" type="submit">Save summary</Button>
              <Button variant="secondary" size="md" type="button" onclick={() => { showSummaryForm = false; }}>Cancel summary</Button>
            </div>
          </form>
      {/snippet}

      {#if showSummaryForm && !editingSummary}
        <div class="mt-2"><Card>{@render summaryForm()}</Card></div>
      {/if}

      <div class="mt-4 flex flex-col gap-4">
        {#if controller.groups.length === 0}
          <p class="text-sm text-muted-foreground">Nothing here.</p>
        {/if}
        {#each controller.groups as group (group.key)}
          <section>
            <h2 class="mb-2 text-sm font-semibold text-muted-foreground">{group.label}</h2>
            {#if group.items.length === 0}
              <p class="text-sm text-muted-foreground">Nothing here.</p>
            {/if}
            <div class="flex flex-col gap-2">
              {#each group.items as item (item.id)}
                {#if item.kind === "entry"}
                  {@const entry = controller.entriesById.get(item.id)}
                  {#if entry}
                    <Card>
                      <div class="flex flex-col gap-2">
                        <div class="flex items-center justify-between gap-2">
                          <p class="text-xs font-medium text-muted-foreground">{formatInstant(log.timeZone, entry.occurredAt)}</p>
                          <div class="flex gap-1">
                            <Button variant="ghost" size="sm" type="button" onclick={() => goto(resolve(`/logs/${log.id}/entries/${entry.id}/edit`))}>Edit</Button>
                            {#if confirmingDelete === entry.id}
                              <Button variant="danger" size="sm" type="button" onclick={() => void deleteEntry(entry.id)}>Confirm delete</Button>
                            {:else}
                              <Button variant="ghost" size="sm" type="button" onclick={() => { confirmingDelete = entry.id; }}>Delete</Button>
                            {/if}
                          </div>
                        </div>
                        {#each controller?.fields ?? [] as field (field.id)}
                          {@const value = entry.values[field.id]}
                          {#if value !== undefined}
                            <div>
                              <p class="text-xs text-muted-foreground">{field.label}{field.archived ? " (archived)" : ""}</p>
                              {#if value.kind === "image"}
                                <ul class="mt-1 flex flex-wrap gap-2">
                                  {#each value.attachmentIds as attachmentId (attachmentId)}
                                    {@const attachment = controller.attachmentsById.get(attachmentId)}
                                    {#if attachment}
                                      <li>
                                        <AttachmentImage {attachment} {readAttachment} />
                                        {#if attachment.caption}<p class="text-xs text-muted-foreground">{attachment.caption}</p>{/if}
                                      </li>
                                    {/if}
                                  {/each}
                                </ul>
                              {:else}
                                <p class="whitespace-pre-wrap text-sm">{renderValue(field, value)}</p>
                              {/if}
                            </div>
                          {/if}
                        {/each}
                      </div>
                    </Card>
                  {/if}
                {:else}
                  {@const summary = controller.summariesById.get(item.id)}
                  {#if summary}
                    <Card>
                      <div class="flex flex-col gap-1">
                        <div class="flex items-center justify-between gap-2">
                          <p class="text-xs font-medium text-muted-foreground">Summary · {formatInstant(log.timeZone, summary.occurredAt)}</p>
                          <div class="flex gap-1">
                            <Button variant="ghost" size="sm" type="button" disabled={showSummaryForm} onclick={() => openSummaryForm(summary)}>Edit summary</Button>
                            {#if confirmingSummaryDelete === summary.id}
                              <Button variant="danger" size="sm" type="button" disabled={showSummaryForm} onclick={() => void deleteSummary(summary.id)}>Confirm delete</Button>
                            {:else}
                              <Button variant="ghost" size="sm" type="button" disabled={showSummaryForm} onclick={() => { confirmingSummaryDelete = summary.id; }}>Delete</Button>
                            {/if}
                          </div>
                        </div>
                        {#if showSummaryForm && editingSummary?.id === summary.id}
                          {@render summaryForm()}
                        {:else}
                          <p class="whitespace-pre-wrap text-sm">{summary.text}</p>
                        {/if}
                      </div>
                    </Card>
                  {/if}
                {/if}
              {/each}
            </div>
          </section>
        {/each}
      </div>
    {:else}
      <p role="status">Loading…</p>
    {/if}
  </Page>
</div>
