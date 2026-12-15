/**
 * Entry and Summary domain model. Entry values are keyed by stable field
 * identity, never by label. Validation here applies to new and edited Entries;
 * historical reads never fail because of required-state changes.
 */

import { type EntryValues, type Field, validateEntryValue } from "./fields";
import { isIsoInstant } from "./time";

export type { EntryValue, EntryValues } from "./fields";

export interface Entry {
  id: string;
  logId: string;
  /** Occurrence instant, ISO 8601 UTC. Editable; defaults to now. */
  occurredAt: string;
  values: EntryValues;
  createdAt: string;
  updatedAt: string;
}

export interface Summary {
  id: string;
  logId: string;
  occurredAt: string;
  text: string;
  createdAt: string;
  updatedAt: string;
}

/**
 * Validate an Entry draft against the active (non-archived) fields of its Log.
 * Archived fields are skipped: they are hidden from new forms but historical
 * values must stay readable. Returns human-readable issues per field id.
 */
export function validateEntry(
  fields: readonly Field[],
  values: EntryValues,
  attachmentCounts: Record<string, number> = {},
  existingValues: EntryValues = {}
): Record<string, string[]> {
  const issues: Record<string, string[]> = {};
  // Time-label fields are derived from the Entry occurrence time and store no value.
  const active = fields
    .filter((field) => !field.archived && field.kind !== "timeLabel")
    .sort((a, b) => a.order - b.order || a.createdAt.localeCompare(b.createdAt));
  for (const field of active) {
    const fieldIssues = validateEntryValue(field, values[field.id], {
      attachmentCount: attachmentCounts[field.id],
      existingValue: existingValues[field.id],
    });
    if (fieldIssues.length > 0) issues[field.id] = fieldIssues;
  }
  return issues;
}

export function isValidOccurredAt(occurredAt: string): boolean {
  return isIsoInstant(occurredAt);
}
