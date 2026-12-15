/**
 * Field definitions and Entry value validation. This module is pure domain
 * logic: it has no SQL, Svelte, notification, or wall-clock dependencies.
 */

import { isIsoInstant, parseDate, parseTime, wallParts } from "./time";

export type FieldKind =
  | "shortText"
  | "multilineText"
  | "number"
  | "boolean"
  | "singleSelect"
  | "multiSelect"
  | "date"
  | "time"
  | "dateTime"
  | "timeLabel"
  | "image";

export const fieldKinds: readonly FieldKind[] = [
  "shortText",
  "multilineText",
  "number",
  "boolean",
  "singleSelect",
  "multiSelect",
  "date",
  "time",
  "dateTime",
  "timeLabel",
  "image",
];

export interface UnitOption {
  id: string;
  label: string;
  symbol?: string;
}

export type NumberUnit =
  | { kind: "none" }
  | { kind: "fixed"; unit: UnitOption }
  | { kind: "selectable"; defaultUnitId: string; units: UnitOption[] };

export interface NumberFieldConfig {
  mode: "integer" | "decimal";
  min?: number;
  max?: number;
  step?: number;
  unit: NumberUnit;
  defaultAmount?: string;
}

export interface ChoiceOption {
  id: string;
  label: string;
  archived: boolean;
}

export interface ImageFieldConfig {
  minCount: number;
  maxCount: number;
}

export interface TimeLabelSlot {
  label: string;
  /** Start of the slot, local wall-clock time "HH:MM" in the Log time zone. */
  from: string;
}

export interface TimeLabelFieldConfig {
  slots: TimeLabelSlot[];
}

export type FieldConfig =
  | { kind: "shortText"; maxLength?: number; defaultText?: string }
  | { kind: "multilineText"; maxLength?: number; defaultText?: string }
  | { kind: "number"; number: NumberFieldConfig }
  | { kind: "boolean"; defaultValue?: boolean }
  | { kind: "singleSelect"; options: ChoiceOption[] }
  | { kind: "multiSelect"; options: ChoiceOption[] }
  | { kind: "date"; defaultDate?: string }
  | { kind: "time"; defaultTime?: string }
  | { kind: "dateTime"; defaultInstant?: string }
  | { kind: "timeLabel"; timeLabel: TimeLabelFieldConfig }
  | { kind: "image"; image: ImageFieldConfig };

export interface Field {
  id: string;
  logId: string;
  kind: FieldKind;
  label: string;
  helpText: string;
  required: boolean;
  order: number;
  archived: boolean;
  config: FieldConfig;
  createdAt: string;
  updatedAt: string;
}

export type EntryValue =
  | { kind: "shortText" | "multilineText"; text: string }
  | { kind: "number"; amount: string; unitId?: string }
  | { kind: "boolean"; value: boolean }
  | { kind: "singleSelect"; optionId: string }
  | { kind: "multiSelect"; optionIds: string[] }
  | { kind: "date"; date: string }
  | { kind: "time"; time: string }
  | { kind: "dateTime"; instant: string }
  | { kind: "image"; attachmentIds: string[] };

export type EntryValues = Record<string, EntryValue>;

/** Application-wide conservative image limits, explained in the field editor. */
export const maxAttachmentsPerField = 10;
export const maxImageBytes = 5 * 1024 * 1024;

function isFiniteNumber(value: unknown): value is number {
  return typeof value === "number" && Number.isFinite(value);
}

function validateUnitOption(
  unit: unknown,
  where: string,
  issues: string[]
): UnitOption | undefined {
  if (typeof unit !== "object" || unit === null) {
    issues.push(`${where} must be an object.`);
    return undefined;
  }
  const candidate = unit as { id?: unknown; label?: unknown; symbol?: unknown };
  if (typeof candidate.id !== "string" || candidate.id.length === 0) {
    issues.push(`${where} needs a stable id.`);
    return undefined;
  }
  if (typeof candidate.label !== "string" || candidate.label.trim().length === 0) {
    issues.push(`${where} needs a label.`);
    return undefined;
  }
  if (candidate.symbol !== undefined && typeof candidate.symbol !== "string") {
    issues.push(`${where} symbol must be text.`);
    return undefined;
  }
  return {
    id: candidate.id,
    label: candidate.label,
    ...(typeof candidate.symbol === "string" ? { symbol: candidate.symbol } : {}),
  };
}

function validateUnit(unit: unknown, where: string, issues: string[]): NumberUnit | undefined {
  if (typeof unit !== "object" || unit === null) {
    issues.push(`${where} must describe the unit configuration.`);
    return undefined;
  }
  const candidate = unit as {
    kind?: unknown;
    unit?: unknown;
    units?: unknown;
    defaultUnitId?: unknown;
  };
  if (candidate.kind === "none") return { kind: "none" };
  if (candidate.kind === "fixed") {
    const parsed = validateUnitOption(candidate.unit, `${where} fixed unit`, issues);
    return parsed ? { kind: "fixed", unit: parsed } : undefined;
  }
  if (candidate.kind === "selectable") {
    if (!Array.isArray(candidate.units) || candidate.units.length === 0) {
      issues.push(`${where} selectable units need at least one unit option.`);
      return undefined;
    }
    const units = candidate.units.map((entry, index) =>
      validateUnitOption(entry, `${where} unit option ${index + 1}`, issues)
    );
    if (units.some((entry) => entry === undefined)) return undefined;
    const parsedUnits = units as UnitOption[];
    if (
      typeof candidate.defaultUnitId !== "string" ||
      !parsedUnits.some((u) => u.id === candidate.defaultUnitId)
    ) {
      issues.push(`${where} default unit must reference one of the unit options.`);
      return undefined;
    }
    return { kind: "selectable", defaultUnitId: candidate.defaultUnitId, units: parsedUnits };
  }
  issues.push(`${where} has an unknown unit kind.`);
  return undefined;
}

function validateChoiceOptions(
  options: unknown,
  where: string,
  issues: string[]
): ChoiceOption[] | undefined {
  if (!Array.isArray(options)) {
    issues.push(`${where} options must be a list.`);
    return undefined;
  }
  const parsed: ChoiceOption[] = [];
  for (const [index, option] of options.entries()) {
    if (typeof option !== "object" || option === null) {
      issues.push(`${where} option ${index + 1} must be an object.`);
      return undefined;
    }
    const candidate = option as { id?: unknown; label?: unknown; archived?: unknown };
    if (typeof candidate.id !== "string" || candidate.id.length === 0) {
      issues.push(`${where} option ${index + 1} needs a stable id.`);
      return undefined;
    }
    if (typeof candidate.label !== "string" || candidate.label.trim().length === 0) {
      issues.push(`${where} option ${index + 1} needs a label.`);
      return undefined;
    }
    parsed.push({
      id: candidate.id,
      label: candidate.label,
      archived: candidate.archived === true,
    });
  }
  return parsed;
}

/** Validate a field definition. Returns human-readable issues; empty means valid. */
export function validateFieldDefinition(field: Field): string[] {
  const issues: string[] = [];
  if (!field.id) issues.push("Field needs a stable id.");
  if (!fieldKinds.includes(field.kind)) issues.push(`Unknown field kind "${field.kind}".`);
  if (!field.label.trim()) issues.push("Field label is required.");
  if (field.order < 0) issues.push("Field order must not be negative.");
  const config = field.config;
  if (config.kind !== field.kind) {
    issues.push(`Field config kind must match the field kind "${field.kind}".`);
    return issues;
  }
  switch (config.kind) {
    case "shortText":
    case "multilineText": {
      if (
        config.maxLength !== undefined &&
        (!isFiniteNumber(config.maxLength) || config.maxLength < 1)
      ) {
        issues.push("Maximum length must be a positive number.");
      }
      if (config.defaultText !== undefined) {
        if (typeof config.defaultText !== "string") {
          issues.push("Default value must be text.");
        } else if (config.maxLength !== undefined && config.defaultText.length > config.maxLength) {
          issues.push(`Default value must be at most ${config.maxLength} characters.`);
        }
      }
      break;
    }
    case "number": {
      const number = config.number;
      if (number.mode !== "integer" && number.mode !== "decimal") {
        issues.push("Number mode must be integer or decimal.");
      }
      for (const [name, value] of [
        ["minimum", number.min],
        ["maximum", number.max],
        ["step", number.step],
      ] as const) {
        if (value !== undefined && !isFiniteNumber(value))
          issues.push(`Number ${name} must be a finite number.`);
      }
      if (number.min !== undefined && number.max !== undefined && number.min > number.max) {
        issues.push("Number minimum must not exceed the maximum.");
      }
      if (number.step !== undefined && number.step <= 0)
        issues.push("Number step must be positive.");
      if (number.defaultAmount !== undefined) {
        const amountIssues: string[] = [];
        validateAmount(number, number.defaultAmount, amountIssues);
        issues.push(...amountIssues.map((issue) => `Default amount: ${issue}`));
      }
      validateUnit(number.unit, "Number field", issues);
      break;
    }
    case "boolean":
      if (config.defaultValue !== undefined && typeof config.defaultValue !== "boolean") {
        issues.push("Default value must be true or false.");
      }
      break;
    case "date":
      if (config.defaultDate !== undefined && !parseDate(config.defaultDate)) {
        issues.push("Default value is not a valid date.");
      }
      break;
    case "time":
      if (config.defaultTime !== undefined && !parseTime(config.defaultTime)) {
        issues.push("Default value is not a valid time.");
      }
      break;
    case "dateTime":
      if (config.defaultInstant !== undefined && !isIsoInstant(config.defaultInstant)) {
        issues.push("Default value is not a valid date and time.");
      }
      break;
    case "timeLabel": {
      const slots = config.timeLabel.slots;
      if (slots.length === 0) issues.push(`Field "${field.label}" needs at least one time label.`);
      for (const slot of slots) {
        if (!slot.label.trim())
          issues.push(`Field "${field.label}" has a time label without a name.`);
        if (!parseTime(slot.from))
          issues.push(`Time label "${slot.label || "(no name)"}" must start at a valid time.`);
      }
      break;
    }
    case "singleSelect":
    case "multiSelect": {
      const options = validateChoiceOptions(config.options, `Field "${field.label}"`, issues);
      if (options && options.length === 0)
        issues.push(`Field "${field.label}" needs at least one option.`);
      if (field.required && options?.every((option) => option.archived)) {
        issues.push(`Required field "${field.label}" needs at least one selectable option.`);
      }
      break;
    }
    case "image": {
      const image = config.image;
      if (!Number.isInteger(image.minCount) || image.minCount < 0)
        issues.push("Image minimum count must be a non-negative integer.");
      if (!Number.isInteger(image.maxCount) || image.maxCount < 1)
        issues.push("Image maximum count must be a positive integer.");
      if (image.minCount > image.maxCount)
        issues.push("Image minimum count must not exceed the maximum.");
      if (image.maxCount > maxAttachmentsPerField) {
        issues.push(`Image fields allow at most ${maxAttachmentsPerField} attachments per Entry.`);
      }
      break;
    }
    default:
      break;
  }
  return issues;
}

/** Validate the entered amount against the number field configuration. */
export function validateAmount(config: NumberFieldConfig, amount: string, issues: string[]): void {
  if (!/^-?\d+(\.\d+)?$/.test(amount.trim())) {
    issues.push(`"${amount}" is not a valid number.`);
    return;
  }
  if (config.mode === "integer" && amount.includes(".")) {
    issues.push("This field only accepts whole numbers.");
    return;
  }
  const value = Number(amount);
  if (!Number.isFinite(value)) {
    issues.push(`"${amount}" is out of range.`);
    return;
  }
  if (config.min !== undefined && value < config.min)
    issues.push(`Must be at least ${config.min}.`);
  if (config.max !== undefined && value > config.max) issues.push(`Must be at most ${config.max}.`);
  if (config.step !== undefined && config.step > 0) {
    const base = config.min ?? 0;
    const remainder = (value - base) / config.step;
    if (Math.abs(remainder - Math.round(remainder)) > 1e-9) {
      issues.push(`Must be in steps of ${config.step}.`);
    }
  }
}

/** Validate one Entry value against its field. `existingAttachments` is the count of stored attachments for image fields. */
export function validateEntryValue(
  field: Field,
  value: EntryValue | undefined,
  options: { attachmentCount?: number; existingValue?: EntryValue } = {}
): string[] {
  const issues: string[] = [];
  const label = field.label || "Field";
  if (value === undefined) {
    if (field.required) issues.push(`${label} is required.`);
    return issues;
  }
  if (value.kind !== field.kind) {
    issues.push(`${label} has an incompatible value type.`);
    return issues;
  }
  switch (value.kind) {
    case "shortText":
    case "multilineText": {
      if (typeof value.text !== "string") {
        issues.push(`${label} must be text.`);
        break;
      }
      if (field.required && value.text.trim().length === 0) issues.push(`${label} is required.`);
      const maxLength = field.config.kind === value.kind ? field.config.maxLength : undefined;
      if (maxLength !== undefined && value.text.length > maxLength) {
        issues.push(`${label} must be at most ${maxLength} characters.`);
      }
      break;
    }
    case "number": {
      const config = field.config.kind === "number" ? field.config.number : undefined;
      if (!config) {
        issues.push(`${label} is not configured as a number field.`);
        break;
      }
      if (value.amount.trim() === "") {
        if (field.required) issues.push(`${label} is required.`);
        return issues;
      }
      validateAmount(config, value.amount, issues);
      const unit = config.unit;
      if (unit.kind === "fixed" && value.unitId !== undefined && value.unitId !== unit.unit.id) {
        issues.push(`${label} always uses the fixed unit "${unit.unit.label}".`);
      }
      if (unit.kind === "selectable") {
        if (value.unitId === undefined) {
          issues.push(`${label} needs a selected unit.`);
        } else if (!unit.units.some((entry) => entry.id === value.unitId)) {
          issues.push(`${label} has an unknown unit selection.`);
        }
      }
      break;
    }
    case "boolean":
      if (typeof value.value !== "boolean") issues.push(`${label} must be true or false.`);
      break;
    case "singleSelect": {
      if (value.optionId === "") {
        if (field.required) issues.push(`${label} is required.`);
        break;
      }
      const choices = field.config.kind === "singleSelect" ? field.config.options : [];
      const option = choices.find((entry) => entry.id === value.optionId);
      if (!option) issues.push(`${label} has an unknown option.`);
      else if (
        option.archived &&
        !(
          options.existingValue?.kind === "singleSelect" &&
          options.existingValue.optionId === value.optionId
        )
      )
        issues.push(`${label} option "${option.label}" is archived and can no longer be selected.`);
      break;
    }
    case "multiSelect": {
      if (value.optionIds.length === 0 && field.required) {
        issues.push(`${label} is required.`);
      }
      if (value.optionIds.length === 0) {
        break;
      }
      const choices = field.config.kind === "multiSelect" ? field.config.options : [];
      for (const optionId of value.optionIds) {
        const option = choices.find((entry) => entry.id === optionId);
        const historical =
          options.existingValue?.kind === "multiSelect" &&
          options.existingValue.optionIds.includes(optionId);
        if (!option) issues.push(`${label} has an unknown option.`);
        else if (option.archived && !historical)
          issues.push(
            `${label} option "${option.label}" is archived and can no longer be selected.`
          );
      }
      if (new Set(value.optionIds).size !== value.optionIds.length) {
        issues.push(`${label} must not repeat an option.`);
      }
      break;
    }
    case "date": {
      if (value.date === "") {
        if (field.required) issues.push(`${label} is required.`);
        break;
      }
      if (!parseDate(value.date)) issues.push(`${label} is not a valid date.`);
      break;
    }
    case "time": {
      if (value.time === "") {
        if (field.required) issues.push(`${label} is required.`);
        break;
      }
      if (!parseTime(value.time)) issues.push(`${label} is not a valid time.`);
      break;
    }
    case "dateTime": {
      if (value.instant === "") {
        if (field.required) issues.push(`${label} is required.`);
        break;
      }
      if (!isIsoInstant(value.instant)) issues.push(`${label} is not a valid date and time.`);
      break;
    }
    case "image": {
      const config = field.config.kind === "image" ? field.config.image : undefined;
      const count = options.attachmentCount ?? value.attachmentIds.length;
      if (!config) {
        issues.push(`${label} is not configured as an image field.`);
        break;
      }
      if (count < config.minCount)
        issues.push(
          `${label} needs at least ${config.minCount} image${config.minCount === 1 ? "" : "s"}.`
        );
      if (count > config.maxCount)
        issues.push(`${label} allows at most ${config.maxCount} images.`);
      if (count > maxAttachmentsPerField) {
        issues.push(
          `${label} allows at most ${maxAttachmentsPerField} images per Entry (application limit).`
        );
      }
      break;
    }
  }
  return issues;
}

/** Default value for a field when a new Entry form opens. */
export function defaultValueFor(field: Field): EntryValue | undefined {
  switch (field.config.kind) {
    case "shortText":
    case "multilineText":
      return { kind: field.config.kind, text: field.config.defaultText ?? "" };
    case "number": {
      const config = field.config.number;
      return {
        kind: "number",
        amount: config.defaultAmount ?? "",
        ...(config.unit.kind === "fixed"
          ? { unitId: config.unit.unit.id }
          : config.unit.kind === "selectable"
            ? { unitId: config.unit.defaultUnitId }
            : {}),
      };
    }
    case "boolean":
      return { kind: "boolean", value: field.config.defaultValue ?? false };
    case "singleSelect":
      return { kind: "singleSelect", optionId: "" };
    case "multiSelect":
      return { kind: "multiSelect", optionIds: [] };
    case "date":
      return { kind: "date", date: field.config.defaultDate ?? "" };
    case "time":
      return { kind: "time", time: field.config.defaultTime ?? "" };
    case "dateTime":
      return { kind: "dateTime", instant: field.config.defaultInstant ?? "" };
    case "timeLabel":
      // Derived from the Entry occurrence time; never stored as a value.
      return undefined;
    case "image":
      return { kind: "image", attachmentIds: [] };
  }
}

/**
 * Label of the time-label slot that covers an Entry instant. The slot that
 * starts last without passing the local time wins; a time before every slot
 * start belongs to the last slot, so the day always carries a label.
 */
export function timeLabelFor(
  field: Field,
  timeZone: string,
  isoInstant: string
): string | undefined {
  if (field.config.kind !== "timeLabel") return undefined;
  const slots = [...field.config.timeLabel.slots].sort((a, b) => a.from.localeCompare(b.from));
  const lastSlot = slots[slots.length - 1];
  if (!lastSlot) return undefined;
  const ms = Date.parse(isoInstant);
  if (Number.isNaN(ms)) return undefined;
  const { hour, minute } = wallParts(timeZone, ms);
  const minutesOfDay = hour * 60 + minute;
  let selected = lastSlot;
  for (const slot of slots) {
    const from = parseTime(slot.from);
    if (!from) continue;
    if (from.hour * 60 + from.minute > minutesOfDay) break;
    selected = slot;
  }
  return selected.label;
}

/** Units never convert: changing the selected unit must not change the amount. */
export function unitLabel(field: Field, unitId: string | undefined): string | undefined {
  const config = field.config.kind === "number" ? field.config.number : undefined;
  if (!config) return undefined;
  if (config.unit.kind === "fixed") return config.unit.unit.symbol ?? config.unit.unit.label;
  if (config.unit.kind === "selectable") {
    const unit = config.unit.units.find((entry) => entry.id === unitId);
    return unit?.symbol ?? unit?.label;
  }
  return undefined;
}
