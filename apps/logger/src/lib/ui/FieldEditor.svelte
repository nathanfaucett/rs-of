<script lang="ts">
/**
 * Editor for a Log's field set. Field type is immutable once created: the UI
 * offers archiving and replacement instead of changing the kind. Removed
 * fields are archived so historical Entry values stay readable.
 */
import Archive from "@lucide/svelte/icons/archive";
import ArchiveRestore from "@lucide/svelte/icons/archive-restore";
import ChevronDown from "@lucide/svelte/icons/chevron-down";
import ChevronUp from "@lucide/svelte/icons/chevron-up";
import Plus from "@lucide/svelte/icons/plus";
import Trash2 from "@lucide/svelte/icons/trash-2";
import { Alert, Button, Checkbox, FormField, Input, Select, Textarea } from "@ofsdk/ui";
import { untrack } from "svelte";
import {
  type ChoiceOption,
  type Field as FieldDef,
  type FieldKind,
  fieldKinds,
  maxAttachmentsPerField,
  maxImageBytes,
  newId,
  type TimeLabelSlot,
  type UnitOption,
  validateFieldDefinition,
} from "$lib/domain";
import { instantToLocalInput, localInputToInstant } from "./datetime";

const kindLabels: Record<FieldKind, string> = {
  shortText: "Short text",
  multilineText: "Multiline text",
  number: "Number",
  boolean: "Yes/No",
  singleSelect: "Single choice",
  multiSelect: "Multiple choice",
  date: "Date",
  time: "Time",
  dateTime: "Date and time",
  timeLabel: "Time label",
  image: "Image",
};

let {
  fields,
  logId,
  timeZone,
  onSave,
}: {
  fields: FieldDef[];
  logId: string;
  timeZone: string;
  onSave: (next: FieldDef[]) => Promise<void>;
} = $props();

// The editor captures the initial field set once; edits are local draft state.
let draft = $state<FieldDef[]>(untrack(() => $state.snapshot(fields)));
let newKind = $state<FieldKind>("shortText");
let issues = $state<string[]>([]);
let saved = $state(false);
let busy = $state(false);

function blankConfig(kind: FieldKind): FieldDef["config"] {
  switch (kind) {
    case "shortText":
      return { kind: "shortText" };
    case "multilineText":
      return { kind: "multilineText" };
    case "number":
      return { kind: "number", number: { mode: "decimal", unit: { kind: "none" } } };
    case "boolean":
      return { kind: "boolean" };
    case "singleSelect":
      return { kind: "singleSelect", options: [{ id: newId(), label: "Option 1", archived: false }] };
    case "multiSelect":
      return { kind: "multiSelect", options: [{ id: newId(), label: "Option 1", archived: false }] };
    case "date":
      return { kind: "date" };
    case "time":
      return { kind: "time" };
    case "dateTime":
      return { kind: "dateTime" };
    case "timeLabel":
      return { kind: "timeLabel", timeLabel: { slots: [] } };
    case "image":
      return { kind: "image", image: { minCount: 0, maxCount: 1 } };
  }
}

function addField() {
  const now = new Date().toISOString();
  draft = [
    ...draft,
    {
      id: newId(),
      logId,
      kind: newKind,
      label: kindLabels[newKind],
      helpText: "",
      required: false,
      order: draft.length,
      archived: false,
      config: blankConfig(newKind),
      createdAt: now,
      updatedAt: now,
    },
  ];
}

function updateField(id: string, patch: Partial<FieldDef>) {
  draft = draft.map((field) => (field.id === id ? { ...field, ...patch, updatedAt: new Date().toISOString() } : field));
}

function updateConfig(id: string, config: FieldDef["config"]) {
  updateField(id, { config });
}

function archiveField(id: string) {
  updateField(id, { archived: true });
}

function restoreField(id: string) {
  updateField(id, { archived: false });
}

function move(id: string, direction: -1 | 1) {
  const index = draft.findIndex((field) => field.id === id);
  const target = index + direction;
  if (index < 0 || target < 0 || target >= draft.length) return;
  const next = [...draft];
  const from: FieldDef | undefined = next[index];
  const to: FieldDef | undefined = next[target];
  if (!from || !to) return;
  next[index] = to;
  next[target] = from;
  draft = next.map((field, position) => ({ ...field, order: position }));
}

function addOption(field: FieldDef) {
  if (field.config.kind !== "singleSelect" && field.config.kind !== "multiSelect") return;
  const options: ChoiceOption[] = [...field.config.options, { id: newId(), label: `Option ${field.config.options.length + 1}`, archived: false }];
  updateConfig(field.id, { ...field.config, options });
}

function updateOption(field: FieldDef, optionId: string, patch: Partial<ChoiceOption>) {
  if (field.config.kind !== "singleSelect" && field.config.kind !== "multiSelect") return;
  const options = field.config.options.map((option) => (option.id === optionId ? { ...option, ...patch } : option));
  updateConfig(field.id, { ...field.config, options });
}

function removeOption(field: FieldDef, optionId: string) {
  if (field.config.kind !== "singleSelect" && field.config.kind !== "multiSelect") return;
  updateConfig(field.id, { ...field.config, options: field.config.options.filter((option) => option.id !== optionId) });
}

function addSlot(field: FieldDef) {
  if (field.config.kind !== "timeLabel") return;
  const slots: TimeLabelSlot[] = [...field.config.timeLabel.slots, { label: `Label ${field.config.timeLabel.slots.length + 1}`, from: "08:00" }];
  updateConfig(field.id, { ...field.config, timeLabel: { slots } });
}

function updateSlot(field: FieldDef, index: number, patch: Partial<TimeLabelSlot>) {
  if (field.config.kind !== "timeLabel") return;
  const slots = field.config.timeLabel.slots.map((slot, position) => (position === index ? { ...slot, ...patch } : slot));
  updateConfig(field.id, { ...field.config, timeLabel: { slots } });
}

function removeSlot(field: FieldDef, index: number) {
  if (field.config.kind !== "timeLabel") return;
  const slots = field.config.timeLabel.slots.filter((_, position) => position !== index);
  updateConfig(field.id, { ...field.config, timeLabel: { slots } });
}

function addUnit(field: FieldDef) {
  if (field.config.kind !== "number" || field.config.number.unit.kind !== "selectable") return;
  const unit = { id: newId(), label: `Unit ${field.config.number.unit.units.length + 1}` };
  const unitConfig = { ...field.config.number.unit, units: [...field.config.number.unit.units, unit], defaultUnitId: field.config.number.unit.defaultUnitId || unit.id };
  updateConfig(field.id, { kind: "number", number: { ...field.config.number, unit: unitConfig } });
}

function updateUnit(field: FieldDef, unitId: string, patch: Partial<{ label: string; symbol: string }>) {
  if (field.config.kind !== "number" || field.config.number.unit.kind !== "selectable") return;
  const units = field.config.number.unit.units.map((unit) => (unit.id === unitId ? { ...unit, ...patch } : unit));
  updateConfig(field.id, { kind: "number", number: { ...field.config.number, unit: { ...field.config.number.unit, units } } });
}

function removeUnit(field: FieldDef, unitId: string) {
  if (field.config.kind !== "number" || field.config.number.unit.kind !== "selectable") return;
  const units = field.config.number.unit.units.filter((unit) => unit.id !== unitId);
  if (units.length === 0) return;
  const firstUnit: UnitOption | undefined = units[0];
  const defaultUnitId = field.config.number.unit.defaultUnitId === unitId && firstUnit ? firstUnit.id : field.config.number.unit.defaultUnitId;
  updateConfig(field.id, { kind: "number", number: { ...field.config.number, unit: { kind: "selectable", units, defaultUnitId } } });
}

async function save() {
  if (busy) return;
  issues = [];
  saved = false;
  for (const field of draft) {
    const found = validateFieldDefinition(field);
    if (found.length > 0) {
      issues = [`Field "${field.label}": ${found.join(" ")}`];
      return;
    }
  }
  busy = true;
  try {
    await onSave(draft);
    saved = true;
  } catch (cause) {
    issues = [cause instanceof Error ? cause.message : "Could not save fields."];
  } finally {
    busy = false;
  }
}
</script>

<div class="flex flex-col gap-5">
  <div class="flex flex-wrap items-center gap-2 rounded-lg bg-muted/50 p-3">
    <Select bind:value={newKind} aria-label="New field kind" disabled={busy}>
      {#each fieldKinds as kind (kind)}
        <option value={kind}>{kindLabels[kind]}</option>
      {/each}
    </Select>
    <Button variant="secondary" size="icon" type="button" title="Add Field" aria-label="Add Field" disabled={busy} onclick={addField}>
      <Plus class="size-4" aria-hidden="true" />
    </Button>
  </div>

  {#each draft as field, index (field.id)}
    <fieldset class="flex min-w-0 flex-col gap-4 rounded-xl border border-border bg-muted/20 p-4" disabled={busy}>
      <legend class="flex items-center gap-2 text-sm font-medium">
        {field.label || kindLabels[field.kind]}
        {#if field.archived}<span class="text-xs text-muted-foreground">(archived)</span>{/if}
        <span class="rounded-md bg-muted px-2 py-1 text-xs font-normal text-muted-foreground">{kindLabels[field.kind]}</span>
      </legend>
      <div class="grid gap-4 sm:grid-cols-[minmax(0,1fr)_minmax(0,1fr)_5rem]">
        <FormField id="field-label-{index}" label="Label">
          {#snippet children(control)}
            <Input {...control} value={field.label} type="text" oninput={(event) => updateField(field.id, { label: event.currentTarget.value })} />
          {/snippet}
        </FormField>
        <FormField id="field-help-{index}" label="Help text">
          {#snippet children(control)}
            <Input {...control} value={field.helpText} type="text" oninput={(event) => updateField(field.id, { helpText: event.currentTarget.value })} />
          {/snippet}
        </FormField>
        <FormField id="field-order-{index}" label="Order">
          {#snippet children(control)}
            <Input {...control} value={String(field.order)} type="number" min="0" class="w-20"
              oninput={(event) => updateField(field.id, { order: Number.parseInt(event.currentTarget.value, 10) || 0 })} />
          {/snippet}
        </FormField>
      </div>
      <div class="flex flex-wrap items-center gap-x-4 gap-y-2 text-sm">
        {#if field.kind !== "timeLabel"}
          <label class="flex items-center gap-2" for="field-required-{index}">
            <Checkbox id="field-required-{index}" checked={field.required} onCheckedChange={(checked) => updateField(field.id, { required: checked === true })} />
            Required
          </label>
        {/if}
        {#if field.archived}
          <Button variant="ghost" size="icon" type="button" title="Unarchive" aria-label="Unarchive" onclick={() => restoreField(field.id)}>
            <ArchiveRestore class="size-4" aria-hidden="true" />
          </Button>
        {:else}
          <Button variant="ghost" size="icon" type="button" title="Archive (keeps history)" aria-label="Archive (keeps history)" onclick={() => archiveField(field.id)}>
            <Archive class="size-4" aria-hidden="true" />
          </Button>
        {/if}
        <Button variant="ghost" size="icon" type="button" title="Move Up" aria-label="Move Up" onclick={() => move(field.id, -1)}>
          <ChevronUp class="size-4" aria-hidden="true" />
        </Button>
        <Button variant="ghost" size="icon" type="button" title="Move Down" aria-label="Move Down" onclick={() => move(field.id, 1)}>
          <ChevronDown class="size-4" aria-hidden="true" />
        </Button>
      </div>

      {#if field.config.kind === "shortText" || field.config.kind === "multilineText"}
        {@const config = field.config}
        <FormField id="field-maxlen-{index}" label="Max length (optional)">
          {#snippet children(control)}
            <Input {...control} value={config.maxLength !== undefined ? String(config.maxLength) : ""} type="number" min="1" class="w-28"
              oninput={(event) => {
                const raw = event.currentTarget.value;
                updateConfig(field.id, { ...config, maxLength: raw ? Number.parseInt(raw, 10) : undefined });
              }} />
          {/snippet}
        </FormField>
        <FormField id="field-default-{index}" label="Default value">
          {#snippet children(control)}
            {#if config.kind === "shortText"}
              <Input {...control} value={config.defaultText ?? ""} type="text"
                oninput={(event) => updateConfig(field.id, { ...config, defaultText: event.currentTarget.value || undefined })} />
            {:else}
              <Textarea {...control} value={config.defaultText ?? ""} rows={3}
                oninput={(event) => updateConfig(field.id, { ...config, defaultText: event.currentTarget.value || undefined })} />
            {/if}
          {/snippet}
        </FormField>
      {:else if field.config.kind === "number"}
        {@const number = field.config.number}
        {#if number}
          <div class="flex flex-wrap items-center gap-2">
            <Select value={number.mode} aria-label="Number mode" onchange={(event) => updateConfig(field.id, { kind: "number", number: { ...number, mode: event.currentTarget.value as "integer" | "decimal" } })}>
              <option value="decimal">Decimal</option>
              <option value="integer">Whole numbers only</option>
            </Select>
            <Input value={number.min !== undefined ? String(number.min) : ""} type="number" placeholder="Min" aria-label="Minimum" class="w-24"
              oninput={(event) => updateConfig(field.id, { kind: "number", number: { ...number, min: event.currentTarget.value ? Number(event.currentTarget.value) : undefined } })} />
            <Input value={number.max !== undefined ? String(number.max) : ""} type="number" placeholder="Max" aria-label="Maximum" class="w-24"
              oninput={(event) => updateConfig(field.id, { kind: "number", number: { ...number, max: event.currentTarget.value ? Number(event.currentTarget.value) : undefined } })} />
            <Input value={number.step !== undefined ? String(number.step) : ""} type="number" placeholder="Step" aria-label="Step" class="w-24"
              oninput={(event) => updateConfig(field.id, { kind: "number", number: { ...number, step: event.currentTarget.value ? Number(event.currentTarget.value) : undefined } })} />
            <Input value={number.defaultAmount ?? ""} type="text" placeholder="Default amount" aria-label="Default amount" class="w-32"
              oninput={(event) => updateConfig(field.id, { kind: "number", number: { ...number, defaultAmount: event.currentTarget.value || undefined } })} />
            <Select value={number.unit.kind} aria-label="Unit kind"
              onchange={(event) => {
                const kind = event.currentTarget.value;
                const unit = kind === "none" ? { kind: "none" as const }
                  : kind === "fixed" ? { kind: "fixed" as const, unit: { id: newId(), label: "Unit" } }
                  : { kind: "selectable" as const, defaultUnitId: newId(), units: [{ id: newId(), label: "Unit 1" }] };
                if (unit.kind === "selectable") {
                  const firstUnit: UnitOption | undefined = unit.units[0];
                  if (firstUnit) unit.defaultUnitId = firstUnit.id;
                }
                updateConfig(field.id, { kind: "number", number: { ...number, unit } });
              }}>
              <option value="none">No unit</option>
              <option value="fixed">One fixed unit</option>
              <option value="selectable">Selectable units</option>
            </Select>
          </div>
          {#if number.unit.kind === "fixed"}
            {@const fixedUnit = number.unit.unit}
            <div class="flex flex-wrap gap-2">
              <Input value={fixedUnit.label} type="text" placeholder="Unit label" aria-label="Fixed unit label"
                oninput={(event) => updateConfig(field.id, { kind: "number", number: { ...number, unit: { kind: "fixed", unit: { ...fixedUnit, label: event.currentTarget.value } } } })} />
              <Input value={fixedUnit.symbol ?? ""} type="text" placeholder="Symbol (optional)" aria-label="Fixed unit symbol" class="w-28"
                oninput={(event) => updateConfig(field.id, { kind: "number", number: { ...number, unit: { kind: "fixed", unit: { ...fixedUnit, symbol: event.currentTarget.value || undefined } } } })} />
            </div>
          {:else if number.unit.kind === "selectable"}
            {@const selectable = number.unit}
            <div class="flex flex-col gap-1">
              {#each selectable.units as unit (unit.id)}
                <div class="flex flex-wrap items-center gap-2">
                  <Input value={unit.label} type="text" placeholder="Unit label" aria-label="Unit label"
                    oninput={(event) => updateUnit(field, unit.id, { label: event.currentTarget.value })} />
                  <Input value={unit.symbol ?? ""} type="text" placeholder="Symbol" aria-label="Unit symbol" class="w-24"
                    oninput={(event) => updateUnit(field, unit.id, { symbol: event.currentTarget.value || undefined })} />
                  <label class="flex items-center gap-1 text-sm" for="unit-default-{unit.id}">
                    <Checkbox id="unit-default-{unit.id}" checked={selectable.defaultUnitId === unit.id}
                      onCheckedChange={(checked) => { if (checked === true) updateConfig(field.id, { kind: "number", number: { ...number, unit: { ...selectable, defaultUnitId: unit.id } } }); }} />
                    Default
                  </label>
                  <Button variant="ghost" size="icon" type="button" title="Remove unit" aria-label="Remove unit" onclick={() => removeUnit(field, unit.id)}>
                    <Trash2 class="size-4" aria-hidden="true" />
                  </Button>
                </div>
              {/each}
              <div><Button variant="secondary" size="icon" type="button" title="Add unit" aria-label="Add unit" onclick={() => addUnit(field)}><Plus class="size-4" aria-hidden="true" /></Button></div>
            </div>
            <p class="text-xs text-muted-foreground">Units never convert: changing the unit does not change the amount.</p>
          {/if}
        {/if}
      {:else if field.config.kind === "boolean"}
        <label class="flex items-center gap-2 text-sm" for="field-default-{index}">
          <Checkbox id="field-default-{index}" checked={field.config.defaultValue === true}
            onCheckedChange={(checked) => updateConfig(field.id, { kind: "boolean", defaultValue: checked === true })} />
          Default value
        </label>
      {:else if field.config.kind === "date"}
        {@const config = field.config}
        <FormField id="field-default-{index}" label="Default value">
          {#snippet children(control)}
            <Input {...control} value={config.defaultDate ?? ""} type="date"
              oninput={(event) => updateConfig(field.id, { kind: "date", defaultDate: event.currentTarget.value || undefined })} />
          {/snippet}
        </FormField>
      {:else if field.config.kind === "time"}
        {@const config = field.config}
        <FormField id="field-default-{index}" label="Default value">
          {#snippet children(control)}
            <Input {...control} value={config.defaultTime ?? ""} type="time"
              oninput={(event) => updateConfig(field.id, { kind: "time", defaultTime: event.currentTarget.value || undefined })} />
          {/snippet}
        </FormField>
      {:else if field.config.kind === "dateTime"}
        {@const config = field.config}
        <FormField id="field-default-{index}" label="Default value" description="Shown in the Log's time zone.">
          {#snippet children(control)}
            <Input {...control} value={config.defaultInstant ? instantToLocalInput(timeZone, config.defaultInstant) : ""} type="datetime-local"
              oninput={(event) => {
                const raw = event.currentTarget.value;
                const instant = raw ? localInputToInstant(timeZone, raw) : undefined;
                if (!raw || instant) updateConfig(field.id, { kind: "dateTime", defaultInstant: instant ?? undefined });
              }} />
          {/snippet}
        </FormField>
      {:else if field.config.kind === "singleSelect" || field.config.kind === "multiSelect"}
        {@const options = field.config.options}
        <div class="flex flex-col gap-1">
          {#each options as option (option.id)}
            <div class="flex flex-wrap items-center gap-2">
              <Input value={option.label} type="text" placeholder="Option label" aria-label="Option label"
                oninput={(event) => updateOption(field, option.id, { label: event.currentTarget.value })} />
              <label class="flex items-center gap-1 text-sm" for="option-archived-{option.id}">
                <Checkbox id="option-archived-{option.id}" checked={option.archived} onCheckedChange={(checked) => updateOption(field, option.id, { archived: checked === true })} />
                Archived
              </label>
              <Button variant="ghost" size="icon" type="button" title="Remove option" aria-label="Remove option" onclick={() => removeOption(field, option.id)}>
                <Trash2 class="size-4" aria-hidden="true" />
              </Button>
            </div>
          {/each}
          <div><Button variant="secondary" size="icon" type="button" title="Add option" aria-label="Add option" onclick={() => addOption(field)}><Plus class="size-4" aria-hidden="true" /></Button></div>
          <p class="text-xs text-muted-foreground">Archived options stay readable in historical Entries but cannot be selected.</p>
        </div>
      {:else if field.kind === "timeLabel"}
        {@const slots = field.config.kind === "timeLabel" ? field.config.timeLabel.slots : []}
        <div class="flex flex-col gap-1">
          {#each slots as slot, slotIndex (slotIndex)}
            <div class="flex flex-wrap items-center gap-2">
              <Input value={slot.label} type="text" placeholder="Label" aria-label="Time label"
                oninput={(event) => updateSlot(field, slotIndex, { label: event.currentTarget.value })} />
              <Input value={slot.from} type="time" aria-label="Starts at" class="w-32"
                oninput={(event) => updateSlot(field, slotIndex, { from: event.currentTarget.value })} />
              <Button variant="ghost" size="icon" type="button" title="Remove label" aria-label="Remove label" onclick={() => removeSlot(field, slotIndex)}>
                <Trash2 class="size-4" aria-hidden="true" />
              </Button>
            </div>
          {/each}
          <div><Button variant="secondary" size="icon" type="button" title="Add label" aria-label="Add label" onclick={() => addSlot(field)}><Plus class="size-4" aria-hidden="true" /></Button></div>
          <p class="text-xs text-muted-foreground">Each Entry shows the label of the latest slot that starts at or before its time, in the Log’s time zone. A time before the first slot uses the last label.</p>
        </div>
      {:else if field.kind === "image"}
        {@const image = field.config.kind === "image" ? field.config.image : undefined}
        {#if image}
          <div class="flex flex-wrap items-center gap-2">
            <Input value={String(image.minCount)} type="number" min="0" aria-label="Minimum images" class="w-28"
              oninput={(event) => updateConfig(field.id, { kind: "image", image: { ...image, minCount: Number.parseInt(event.currentTarget.value, 10) || 0 } })} />
            <Input value={String(image.maxCount)} type="number" min="1" max={maxAttachmentsPerField} aria-label="Maximum images" class="w-28"
              oninput={(event) => updateConfig(field.id, { kind: "image", image: { ...image, maxCount: Number.parseInt(event.currentTarget.value, 10) || 1 } })} />
          </div>
          <p class="text-xs text-muted-foreground">
            Application-wide limits: at most {maxAttachmentsPerField} images per field, {maxImageBytes / (1024 * 1024)} MiB per image.
          </p>
        {/if}
      {/if}
    </fieldset>
  {/each}

  {#if issues.length > 0}
    <Alert tone="danger">
      <ul class="list-disc pl-4">
        {#each issues as issue (issue)}<li>{issue}</li>{/each}
      </ul>
    </Alert>
  {/if}
  {#if saved}<p class="text-xs text-green-600" role="status">Fields saved.</p>{/if}
  <div class="flex justify-end border-t pt-4"><Button variant="primary" size="md" type="button" disabled={busy} onclick={() => void save()}>{busy ? "Saving…" : "Save Fields"}</Button></div>
</div>
