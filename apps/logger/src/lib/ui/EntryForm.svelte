<script lang="ts">
/**
 * Dynamic Entry form driven by the Log's active fields. Values are keyed by
 * stable field identity. Validation runs through the domain module before the
 * draft is handed to the store.
 */
import X from "@lucide/svelte/icons/x";
import { Alert, Button, Checkbox, FormField, focusFirstInvalid, Input, Select, Textarea } from "@ofsdk/ui";
import { untrack } from "svelte";
import {
  type Attachment,
  defaultValueFor,
  type EntryValue,
  type EntryValues,
  type Field as FieldDef,
  timeLabelFor,
  validateEntry,
} from "$lib/domain";
import type { NewAttachment } from "$lib/store/attachments";
import type { EntryDraft, EntrySave, LoggerStore } from "$lib/store/logger";
import { instantToLocalInput, localInputToInstant } from "./datetime";
import ImageInput from "./ImageInput.svelte";


let {
  logId,
  entryId = null,
  timeZone,
  fields,
  initialOccurredAt,
  initialUpdatedAt,
  initialValues,
  existingAttachments,
  readAttachment,
  submitLabel,
  onsubmit,
  oncancel,
}: {
  logId: string;
  entryId?: string | null;
  timeZone: string;
  fields: FieldDef[];
  initialOccurredAt: string;
  initialUpdatedAt?: string;
  initialValues: EntryValues;
  existingAttachments: Map<string, Attachment>;
  readAttachment: LoggerStore["readAttachment"];
  submitLabel: string;
  onsubmit: (draft: EntryDraft) => Promise<void>;
  oncancel: () => void;
} = $props();

// The form captures the initial occurrence time and values once; edits are local draft state.
const save: EntrySave = untrack(() => ({
  expectedUpdatedAt: initialUpdatedAt,
  expectedValues: initialValues,
}));
let occurredLocal = $state(untrack(() => instantToLocalInput(timeZone, initialOccurredAt)));
let values = $state<EntryValues>(
  untrack(() => {
    const next: EntryValues = { ...initialValues };
    // Derived fields, such as a time label, have no default and stay absent.
    for (const field of fields) {
      const fallback = defaultValueFor(field);
      if (next[field.id] === undefined && fallback !== undefined) next[field.id] = fallback;
    }
    return next;
  })
);
let pending = $state<NewAttachment[]>([]);
let issues = $state<Record<string, string[]>>({});
let formError = $state("");
let busy = $state(false);

function setValue(fieldId: string, value: EntryValue | undefined) {
  const next = { ...values };
  if (value === undefined) delete next[fieldId];
  else next[fieldId] = value;
  values = next;
}

function toggleMultiSelect(field: FieldDef, optionId: string, checked: boolean) {
  const current = values[field.id];
  if (current?.kind !== "multiSelect") return;
  const optionIds = checked
    ? [...current.optionIds, optionId]
    : current.optionIds.filter((id) => id !== optionId);
  setValue(field.id, { kind: "multiSelect", optionIds });
}

function fieldIssues(field: FieldDef): { message: string }[] {
  return (issues[field.id] ?? []).map((message) => ({ message }));
}

async function submit(form: HTMLFormElement) {
  if (busy) return;
  formError = "";
  issues = {};
  const occurredAt = localInputToInstant(timeZone, occurredLocal);
  if (!occurredAt) {
    formError = "Enter a valid date and time.";
    return;
  }
  const attachmentCounts: Record<string, number> = {};
  for (const [fieldId, value] of Object.entries(values)) {
    if (value?.kind === "image") attachmentCounts[fieldId] = value.attachmentIds.length;
  }
  const found = validateEntry(fields, values, attachmentCounts, initialValues);
  if (Object.keys(found).length > 0) {
    issues = found;
    await focusFirstInvalid(form);
    return;
  }
  busy = true;
  try {
    await onsubmit({ occurredAt, values, newAttachments: pending, save });
  } catch (cause) {
    formError = cause instanceof Error ? cause.message : "Could not save this Entry.";
  } finally {
    busy = false;
  }
}
</script>

<form class="flex flex-col gap-6" onsubmit={(event) => { event.preventDefault(); void submit(event.currentTarget); }}>
  {#if formError}<Alert tone="danger">{formError}</Alert>{/if}

  <FormField id="occurred-at" label="Date & Time" description="When this happened, shown in the log’s time zone." required>
    {#snippet children(control)}
      <Input {...control} name="occurred-at" autocomplete="off" bind:value={occurredLocal} type="datetime-local" required disabled={busy} />
    {/snippet}
  </FormField>

  {#each fields as field (field.id)}
    {@const value = values[field.id]}
    <FormField group={field.kind === "multiSelect" || field.kind === "image" || field.kind === "timeLabel"} id="field-{field.id}" label={field.label} description={field.helpText || undefined} required={field.required} issues={fieldIssues(field)}>
      {#snippet children(control)}
        {#if field.kind === "shortText" && value?.kind === "shortText"}
          <Input {...control} name={field.id} autocomplete="off" required={undefined} value={value.text} type="text" disabled={busy}
            oninput={(event) => setValue(field.id, { kind: "shortText", text: event.currentTarget.value })} />
        {:else if field.kind === "multilineText" && value?.kind === "multilineText"}
          <Textarea {...control} name={field.id} autocomplete="off" required={undefined} value={value.text} rows={4} disabled={busy}
            oninput={(event) => setValue(field.id, { kind: "multilineText", text: event.currentTarget.value })} />
        {:else if field.kind === "number" && value?.kind === "number"}
          {@const numberConfig = field.config.kind === "number" ? field.config.number : undefined}
          <div class="flex items-center gap-2">
            <Input {...control} name={field.id} autocomplete="off" required={undefined} value={value.amount} type="text" inputmode="decimal" placeholder="0" class="flex-1" disabled={busy}
              oninput={(event) => setValue(field.id, { ...value, amount: event.currentTarget.value })} />
            {#if numberConfig?.unit.kind === "fixed"}
              <span class="text-sm text-muted-foreground">{numberConfig.unit.unit.symbol ?? numberConfig.unit.unit.label}</span>
            {:else if numberConfig?.unit.kind === "selectable"}
              <Select
                value={value.unitId ?? numberConfig.unit.defaultUnitId}
                disabled={busy}
                aria-label="Unit"
                onchange={(event) => setValue(field.id, { ...value, unitId: event.currentTarget.value })}
              >
                {#each numberConfig.unit.units as unit (unit.id)}
                  <option value={unit.id}>{unit.label}{unit.symbol ? ` (${unit.symbol})` : ""}</option>
                {/each}
              </Select>
            {/if}
          </div>
        {:else if field.kind === "boolean" && value?.kind === "boolean"}
          <Checkbox {...control} required={undefined} checked={value.value} disabled={busy} aria-label={field.label}
            onCheckedChange={(checked) => setValue(field.id, { kind: "boolean", value: checked === true })} />
        {:else if field.kind === "singleSelect" && value?.kind === "singleSelect"}
          {@const options = field.config.kind === "singleSelect" ? field.config.options : []}
          <Select {...control} required={undefined} value={value.optionId} disabled={busy}
            onchange={(event) => setValue(field.id, { kind: "singleSelect", optionId: event.currentTarget.value })}>
            <option value="">—</option>
            {#each options as option (option.id)}
              <option value={option.id} disabled={option.archived}>{option.label}{option.archived ? " (archived)" : ""}</option>
            {/each}
          </Select>
        {:else if field.kind === "multiSelect" && value?.kind === "multiSelect"}
          {@const options = field.config.kind === "multiSelect" ? field.config.options : []}
          <div class="flex flex-col gap-1">
            {#each options as option (option.id)}
              <label class="flex items-center gap-2 text-sm" for="ms-option-{field.id}-{option.id}">
                <Checkbox id="ms-option-{field.id}-{option.id}" checked={value.optionIds.includes(option.id)} disabled={busy || option.archived}
                  onCheckedChange={(checked) => toggleMultiSelect(field, option.id, checked === true)} />
                {option.label}{option.archived ? " (archived)" : ""}
              </label>
            {/each}
          </div>
        {:else if field.kind === "date" && value?.kind === "date"}
          <Input {...control} required={undefined} value={value.date} type="date" disabled={busy}
            oninput={(event) => setValue(field.id, { kind: "date", date: event.currentTarget.value })} />
        {:else if field.kind === "time" && value?.kind === "time"}
          <Input {...control} required={undefined} value={value.time} type="time" disabled={busy}
            oninput={(event) => setValue(field.id, { kind: "time", time: event.currentTarget.value })} />
        {:else if field.kind === "dateTime" && value?.kind === "dateTime"}
          <Input {...control} required={undefined} value={value.instant ? instantToLocalInput(timeZone, value.instant) : ""} type="datetime-local" disabled={busy}
            oninput={(event) => setValue(field.id, { kind: "dateTime", instant: localInputToInstant(timeZone, event.currentTarget.value) ?? "" })} />
        {:else if field.kind === "timeLabel"}
          {@const label = timeLabelFor(field, timeZone, localInputToInstant(timeZone, occurredLocal) ?? initialOccurredAt)}
          <p class="text-sm font-medium text-muted-foreground">{label ?? "No label covers this time."}</p>
        {:else if field.kind === "image" && value?.kind === "image"}
          <ImageInput
            {field}
            {logId}
            {entryId}
            attachmentIds={value.attachmentIds}
            onAttachmentIdsChange={(ids) => setValue(field.id, { ...value, attachmentIds: ids })}
            bind:pending
            existing={existingAttachments}
            {readAttachment}
            disabled={busy}
          />
        {/if}
      {/snippet}
    </FormField>
  {/each}

  <div class="flex flex-wrap items-center justify-end gap-2 border-t pt-4">
    <Button variant="secondary" size="icon" type="button" title="Cancel" aria-label="Cancel" disabled={busy} onclick={oncancel}>
      <X class="size-4" aria-hidden="true" />
    </Button>
    <Button variant="primary" size="md" type="submit" disabled={busy}>{busy ? "Saving…" : submitLabel}</Button>
  </div>
</form>
