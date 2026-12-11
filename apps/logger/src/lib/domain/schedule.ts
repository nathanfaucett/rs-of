/**
 * Reminder Schedule recurrence. A Log has zero or one schedule; the schedule
 * only controls reminders and never restricts Entry creation. There is no
 * cron or RRULE: custom recurrence is every N days, every N weeks with
 * selected weekdays, or every N months with selected month days. Monthly
 * occurrences on dates absent from a month are skipped, not moved. Callers
 * supply the current time; this module owns no wall clock.
 */

import {
  addDays,
  dateString,
  daysBetween,
  monthDays,
  parseDate,
  parseTime,
  startOfWeek,
  wallDate,
  wallParts,
  wallToInstant,
} from "./time";

export type Recurrence =
  | { kind: "everyNDays"; n: number }
  | { kind: "everyNWeeks"; n: number; weekdays: number[] }
  | { kind: "everyNMonths"; n: number; monthDays: number[] };

export interface ReminderSchedule {
  enabled: boolean;
  /** Local wall-clock times, HH:MM, in the Log time zone. */
  times: string[];
  recurrence: Recurrence;
  /** Optional local start date (YYYY-MM-DD). */
  startDate?: string;
  /** Optional local end date (YYYY-MM-DD), inclusive. */
  endDate?: string;
  /** Minutes before the scheduled time that the reminder fires. */
  offsetMinutes?: number;
}

/** Maximum number of days scanned when looking for the next occurrence. */
const scanHorizonDays = 3700; // ~10 years

export function validateSchedule(schedule: ReminderSchedule): string[] {
  const issues: string[] = [];
  if (!Array.isArray(schedule.times) || schedule.times.length === 0) {
    issues.push("At least one reminder time is required.");
  } else {
    for (const time of schedule.times) {
      if (!parseTime(time)) issues.push(`"${time}" is not a valid HH:MM time.`);
    }
    if (new Set(schedule.times).size !== schedule.times.length) {
      issues.push("Reminder times must not repeat.");
    }
  }
  const recurrence = schedule.recurrence;
  if (
    recurrence.kind === "everyNDays" ||
    recurrence.kind === "everyNWeeks" ||
    recurrence.kind === "everyNMonths"
  ) {
    if (!Number.isInteger(recurrence.n) || recurrence.n < 1)
      issues.push("Interval N must be a positive whole number.");
  } else {
    issues.push("Unknown recurrence kind.");
  }
  if (recurrence.kind === "everyNWeeks") {
    if (!Array.isArray(recurrence.weekdays) || recurrence.weekdays.length === 0) {
      issues.push("Select at least one weekday.");
    } else if (
      recurrence.weekdays.some(
        (weekday) => !Number.isInteger(weekday) || weekday < 0 || weekday > 6
      )
    ) {
      issues.push("Weekdays must be 0 (Sunday) through 6 (Saturday).");
    }
  }
  if (recurrence.kind === "everyNMonths") {
    if (!Array.isArray(recurrence.monthDays) || recurrence.monthDays.length === 0) {
      issues.push("Select at least one month day.");
    } else if (recurrence.monthDays.some((day) => !Number.isInteger(day) || day < 1 || day > 31)) {
      issues.push("Month days must be 1 through 31.");
    }
  }
  if (schedule.startDate !== undefined && !parseDate(schedule.startDate)) {
    issues.push("Start date must be a valid YYYY-MM-DD date.");
  }
  if (schedule.endDate !== undefined && !parseDate(schedule.endDate)) {
    issues.push("End date must be a valid YYYY-MM-DD date.");
  }
  if (
    schedule.startDate &&
    schedule.endDate &&
    daysBetween(schedule.startDate, schedule.endDate) < 0
  ) {
    issues.push("End date must not be before the start date.");
  }
  if (
    schedule.offsetMinutes !== undefined &&
    (!Number.isFinite(schedule.offsetMinutes) ||
      schedule.offsetMinutes < 0 ||
      schedule.offsetMinutes > 24 * 60)
  ) {
    issues.push("Reminder offset must be between 0 and 1440 minutes.");
  }
  return issues;
}

function recurrenceMatches(recurrence: Recurrence, baseDate: string, date: string): boolean {
  const weekday = new Date(
    Date.UTC(
      Number.parseInt(date.slice(0, 4), 10),
      Number.parseInt(date.slice(5, 7), 10) - 1,
      Number.parseInt(date.slice(8, 10), 10)
    )
  ).getUTCDay();
  const parsed = parseDate(date);
  if (!parsed) return false;
  switch (recurrence.kind) {
    case "everyNDays":
      return daysBetween(baseDate, date) % recurrence.n === 0;
    case "everyNWeeks": {
      const baseWeek = startOfWeek(baseDate, 0);
      const week = startOfWeek(date, 0);
      const weekDiff = Math.round(daysBetween(baseWeek, week) / 7);
      return weekDiff % recurrence.n === 0 && recurrence.weekdays.includes(weekday);
    }
    case "everyNMonths": {
      const base = parseDate(baseDate);
      if (!base) return false;
      const monthDiff = (parsed.year - base.year) * 12 + (parsed.month - base.month);
      if (monthDiff % recurrence.n !== 0) return false;
      if (!recurrence.monthDays.includes(parsed.day)) return false;
      // Skip month days absent from this month rather than moving them.
      return parsed.day <= monthDays(parsed.year, parsed.month);
    }
  }
}

/**
 * The next future occurrence instant (ISO 8601 UTC) for `schedule` in
 * `timeZone`, strictly after `fromInstant` (ISO). Returns undefined when the
 * schedule has no future occurrence within the scan horizon. Daylight-saving
 * gaps shift forward by the gap; repeated local times select the earlier
 * instant (see `wallToInstant`).
 */
export function nextOccurrence(
  schedule: ReminderSchedule,
  timeZone: string,
  fromInstant: string
): string | undefined {
  const fromMs = Date.parse(fromInstant);
  if (Number.isNaN(fromMs)) return undefined;
  if (!schedule.enabled || schedule.times.length === 0) return undefined;
  const fromDate = wallDate(timeZone, fromMs);
  // The recurrence phase anchors at the start date (or "today" without one);
  // the scan starts at the later of the anchor and today.
  const anchorDate = schedule.startDate ?? fromDate;
  const baseDate =
    schedule.startDate && schedule.startDate > fromDate ? schedule.startDate : fromDate;
  const times = [...schedule.times].sort();
  let best: number | undefined;
  for (let offset = 0; offset < scanHorizonDays; offset++) {
    const date = addDays(baseDate, offset);
    if (schedule.endDate && date > schedule.endDate) break;
    if (schedule.startDate && date < schedule.startDate) continue;
    if (!recurrenceMatches(schedule.recurrence, anchorDate, date)) continue;
    const parsed = parseDate(date);
    if (!parsed) continue;
    for (const time of times) {
      const parsedTime = parseTime(time);
      if (!parsedTime) continue;
      const wallMs = wallToInstant(
        timeZone,
        parsed.year,
        parsed.month,
        parsed.day,
        parsedTime.hour,
        parsedTime.minute
      );
      const fireMs = wallMs - (schedule.offsetMinutes ?? 0) * 60_000;
      if (fireMs > fromMs && (best === undefined || fireMs < best)) best = fireMs;
    }
    if (best !== undefined) break; // first matching day yields the earliest times
  }
  return best === undefined ? undefined : new Date(best).toISOString();
}

/** Human-readable summary of the schedule's local wall-clock meaning. */
export function describeSchedule(schedule: ReminderSchedule): string {
  const times = [...schedule.times].sort().join(", ");
  switch (schedule.recurrence.kind) {
    case "everyNDays":
      return `Every ${schedule.recurrence.n === 1 ? "" : `${schedule.recurrence.n} `}day${schedule.recurrence.n === 1 ? "" : "s"} at ${times}`;
    case "everyNWeeks": {
      const weekdays = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
      const days = [...schedule.recurrence.weekdays]
        .sort((a, b) => a - b)
        .map((d) => weekdays[d])
        .join(", ");
      return `Every ${schedule.recurrence.n === 1 ? "" : `${schedule.recurrence.n} `}week${schedule.recurrence.n === 1 ? "" : "s"} on ${days} at ${times}`;
    }
    case "everyNMonths": {
      const days = [...schedule.recurrence.monthDays].sort((a, b) => a - b).join(", ");
      return `Every ${schedule.recurrence.n === 1 ? "" : `${schedule.recurrence.n} `}month${schedule.recurrence.n === 1 ? "" : "s"} on day ${days} at ${times}`;
    }
  }
}

export function wallClockOf(instantIso: string, timeZone: string): string {
  const parts = wallParts(timeZone, Date.parse(instantIso));
  return `${dateString(parts.year, parts.month, parts.day)} ${`${parts.hour}`.padStart(2, "0")}:${`${parts.minute}`.padStart(2, "0")}`;
}
