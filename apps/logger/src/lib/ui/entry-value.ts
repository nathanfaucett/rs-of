/**
 * Display text of one Entry value. The record card and the Entry details dialog
 * share it, so a value reads the same wherever the Entry shows.
 */
import { type EntryValue, type Field as FieldDef, unitLabel } from "$lib/domain";

function optionLabel(field: FieldDef, optionId: string): string {
  if (field.config.kind !== "singleSelect" && field.config.kind !== "multiSelect") return optionId;
  return field.config.options.find((option) => option.id === optionId)?.label ?? optionId;
}

export function entryValueText(field: FieldDef | undefined, value: EntryValue | undefined): string {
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
