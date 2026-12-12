/**
 * Log domain model and validation. A Log owns its fields, time zone, history
 * defaults, and its optional Reminder Schedule. There is no separate Log Type
 * entity.
 */

import { type Field, validateFieldDefinition } from "./fields";
import type { ReminderSchedule } from "./schedule";
import { validateSchedule } from "./schedule";
import { isValidTimeZone } from "./time";

export type Grouping = "none" | "day" | "week" | "month";

export const groupings: readonly Grouping[] = ["none", "day", "week", "month"];

export interface LogHistoryDefaults {
  grouping: Grouping;
  firstWeekday: number; // 0 = Sunday .. 6 = Saturday
}

export interface Log {
  id: string;
  name: string;
  timeZone: string;
  history: LogHistoryDefaults;
  schedule: ReminderSchedule | null;
  createdAt: string;
  updatedAt: string;
}

export function validateLog(log: Log, fields: readonly Field[]): string[] {
  const issues: string[] = [];
  if (!log.id) issues.push("Log needs a stable id.");
  if (!log.name.trim()) issues.push("Log name is required.");
  if (!isValidTimeZone(log.timeZone))
    issues.push(`"${log.timeZone}" is not a valid IANA time zone.`);
  if (!groupings.includes(log.history.grouping)) issues.push("Unknown history grouping.");
  if (
    !Number.isInteger(log.history.firstWeekday) ||
    log.history.firstWeekday < 0 ||
    log.history.firstWeekday > 6
  ) {
    issues.push("First weekday must be 0 (Sunday) through 6 (Saturday).");
  }
  if (log.schedule)
    issues.push(...validateSchedule(log.schedule).map((issue) => `Reminder schedule: ${issue}`));
  const fieldIds = new Set<string>();
  for (const field of fields) {
    if (field.logId !== log.id) issues.push(`Field "${field.label}" belongs to another Log.`);
    if (fieldIds.has(field.id)) issues.push(`Duplicate field id "${field.id}".`);
    fieldIds.add(field.id);
    issues.push(
      ...validateFieldDefinition(field).map((issue) => `Field "${field.label}": ${issue}`)
    );
  }
  return issues;
}
