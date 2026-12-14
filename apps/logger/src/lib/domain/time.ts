/**
 * Time-zone helpers. Logger stores every occurrence as an unambiguous UTC
 * instant (ISO 8601) and derives wall-clock presentation from the Log's IANA
 * time zone. Reminder wall-clock times resolve through `wallToInstant`, which
 * implements the specified daylight-saving behavior: a nonexistent local time
 * shifts forward by the gap, and a repeated local time selects the earlier
 * instant.
 */

export interface WallParts {
  year: number;
  month: number; // 1-12
  day: number; // 1-31
  hour: number; // 0-23
  minute: number; // 0-59
  weekday: number; // 0 = Sunday .. 6 = Saturday
}

const partsFormatters = new Map<string, Intl.DateTimeFormat>();

function partsFormatter(timeZone: string): Intl.DateTimeFormat {
  let formatter = partsFormatters.get(timeZone);
  if (!formatter) {
    formatter = new Intl.DateTimeFormat("en-US", {
      timeZone,
      hourCycle: "h23",
      year: "numeric",
      month: "numeric",
      day: "numeric",
      hour: "numeric",
      minute: "numeric",
      weekday: "short",
    });
    partsFormatters.set(timeZone, formatter);
  }
  return formatter;
}

const weekdays = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"] as const;

/** Wall-clock parts of an instant in `timeZone`. */
export function wallParts(timeZone: string, instantMs: number): WallParts {
  const parts = partsFormatter(timeZone).formatToParts(new Date(instantMs));
  const values: Partial<WallParts> = { weekday: 0 };
  for (const part of parts) {
    if (part.type === "weekday") {
      values.weekday = weekdays.indexOf(part.value as (typeof weekdays)[number]);
    } else if (
      part.type === "year" ||
      part.type === "month" ||
      part.type === "day" ||
      part.type === "hour" ||
      part.type === "minute"
    ) {
      values[part.type] = Number.parseInt(part.value, 10);
    }
  }
  return {
    year: values.year ?? 0,
    month: values.month ?? 0,
    day: values.day ?? 0,
    hour: values.hour === 24 ? 0 : (values.hour ?? 0),
    minute: values.minute ?? 0,
    weekday: values.weekday ?? 0,
  };
}

/** Minutes east of UTC that `timeZone` observes at `instantMs`. */
export function offsetMinutesAt(timeZone: string, instantMs: number): number {
  const wall = wallParts(timeZone, instantMs);
  const asUtc = Date.UTC(wall.year, wall.month - 1, wall.day, wall.hour, wall.minute);
  // Seconds precision is enough for offset detection at minute granularity.
  return Math.round((asUtc - Math.floor(instantMs / 60_000) * 60_000) / 60_000);
}

export function dateString(year: number, month: number, day: number): string {
  return `${year}-${`${month}`.padStart(2, "0")}-${`${day}`.padStart(2, "0")}`;
}

export function timeString(hour: number, minute: number): string {
  return `${`${hour}`.padStart(2, "0")}:${`${minute}`.padStart(2, "0")}`;
}

function sameWall(timeZone: string, instantMs: number, wall: Omit<WallParts, "weekday">): boolean {
  const parts = wallParts(timeZone, instantMs);
  return (
    parts.year === wall.year &&
    parts.month === wall.month &&
    parts.day === wall.day &&
    parts.hour === wall.hour &&
    parts.minute === wall.minute
  );
}

/**
 * Resolve a local wall-clock time in `timeZone` to a UTC instant (ms).
 * - Normal time: the unique matching instant.
 * - DST gap (nonexistent local time): shift the wall time forward by the gap.
 * - DST overlap (repeated local time): select the earlier instant.
 */
export function wallToInstant(
  timeZone: string,
  year: number,
  month: number,
  day: number,
  hour: number,
  minute: number
): number {
  const wall = { year, month, day, hour, minute };
  const naive = Date.UTC(year, month - 1, day, hour, minute);
  const offset1 = offsetMinutesAt(timeZone, naive);
  const candidate1 = naive - offset1 * 60_000;
  const offset2 = offsetMinutesAt(timeZone, candidate1);
  const candidate2 = naive - offset2 * 60_000;
  const valid = [candidate1, candidate2].filter((candidate) => sameWall(timeZone, candidate, wall));
  if (valid.length > 0) return Math.min(...valid);
  // The wall time falls inside a DST gap. Shift the wall time forward by the
  // gap and resolve the shifted wall time, which exists. `naive` is the wall
  // time as a UTC timestamp, so adding the gap and reading UTC fields yields
  // the shifted wall time directly.
  const gapMinutes = Math.abs(offset2 - offset1);
  if (gapMinutes === 0) return Math.min(candidate1, candidate2);
  const shifted = new Date(naive + gapMinutes * 60_000);
  return wallToInstant(
    timeZone,
    shifted.getUTCFullYear(),
    shifted.getUTCMonth() + 1,
    shifted.getUTCDate(),
    shifted.getUTCHours(),
    shifted.getUTCMinutes()
  );
}

/** ISO instant (UTC) for a wall date at 00:00 in `timeZone`. */
export function startOfDayInstant(timeZone: string, date: string): number {
  const [year, month, day] = date.split("-").map((value) => Number.parseInt(value, 10));
  return wallToInstant(timeZone, year ?? 1970, month ?? 1, day ?? 1, 0, 0);
}

/** Wall date (YYYY-MM-DD) of an instant in `timeZone`. */
export function wallDate(timeZone: string, instantMs: number): string {
  const wall = wallParts(timeZone, instantMs);
  return dateString(wall.year, wall.month, wall.day);
}

export function isValidTimeZone(timeZone: string): boolean {
  try {
    new Intl.DateTimeFormat("en-US", { timeZone }).format(new Date());
    return true;
  } catch {
    return false;
  }
}

export function browserTimeZone(): string {
  return Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
}

const labelFormatters = new Map<string, Intl.DateTimeFormat>();

function labelFormatter(
  timeZone: string,
  options: Intl.DateTimeFormatOptions
): Intl.DateTimeFormat {
  const key = `${timeZone}|${JSON.stringify(options)}`;
  let formatter = labelFormatters.get(key);
  if (!formatter) {
    formatter = new Intl.DateTimeFormat("en-US", { timeZone, ...options });
    labelFormatters.set(key, formatter);
  }
  return formatter;
}

export function formatInstant(timeZone: string, isoInstant: string): string {
  const ms = Date.parse(isoInstant);
  if (Number.isNaN(ms)) return isoInstant;
  return labelFormatter(timeZone, {
    year: "numeric",
    month: "short",
    day: "numeric",
    hour: "numeric",
    minute: "2-digit",
  }).format(new Date(ms));
}

export function formatDayLabel(timeZone: string, date: string): string {
  const ms = startOfDayInstant(timeZone, date);
  return labelFormatter(timeZone, {
    weekday: "short",
    year: "numeric",
    month: "short",
    day: "numeric",
  }).format(new Date(ms));
}

/** Wall-clock day of an instant in `timeZone`, for example "Mon, Dec 14". */
export function formatDayOfInstant(timeZone: string, isoInstant: string): string {
  const ms = Date.parse(isoInstant);
  if (Number.isNaN(ms)) return isoInstant;
  return formatDayLabel(timeZone, wallDate(timeZone, ms));
}

/** Wall-clock time of an instant in `timeZone`, for example "3:34 PM". */
export function formatTimeOfInstant(timeZone: string, isoInstant: string): string {
  const ms = Date.parse(isoInstant);
  if (Number.isNaN(ms)) return isoInstant;
  return labelFormatter(timeZone, { hour: "numeric", minute: "2-digit" }).format(new Date(ms));
}

export function formatMonthLabel(timeZone: string, year: number, month: number): string {
  return labelFormatter(timeZone, { year: "numeric", month: "long" }).format(
    new Date(wallToInstant(timeZone, year, month, 1, 0, 0))
  );
}

/** Start date (YYYY-MM-DD) of the week containing `date`, honoring `firstWeekday`. */
export function startOfWeek(date: string, firstWeekday: number): string {
  const [year, month, day] = date.split("-").map((value) => Number.parseInt(value, 10));
  const weekday = new Date(Date.UTC(year ?? 1970, (month ?? 1) - 1, day ?? 1)).getUTCDay();
  const shift = (weekday - firstWeekday + 7) % 7;
  const start = new Date(Date.UTC(year ?? 1970, (month ?? 1) - 1, (day ?? 1) - shift));
  return dateString(start.getUTCFullYear(), start.getUTCMonth() + 1, start.getUTCDate());
}

export function addDays(date: string, days: number): string {
  const [year, month, day] = date.split("-").map((value) => Number.parseInt(value, 10));
  const next = new Date(Date.UTC(year ?? 1970, (month ?? 1) - 1, (day ?? 1) + days));
  return dateString(next.getUTCFullYear(), next.getUTCMonth() + 1, next.getUTCDate());
}

export function daysBetween(fromDate: string, toDate: string): number {
  const parse = (value: string) => {
    const [year, month, day] = value.split("-").map((part) => Number.parseInt(part, 10));
    return Date.UTC(year ?? 1970, (month ?? 1) - 1, day ?? 1);
  };
  return Math.round((parse(toDate) - parse(fromDate)) / 86_400_000);
}

export function monthDays(year: number, month: number): number {
  return new Date(Date.UTC(year, month, 0)).getUTCDate();
}

export function parseDate(date: string): { year: number; month: number; day: number } | undefined {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date);
  if (!match) return undefined;
  const year = Number.parseInt(match[1] ?? "", 10);
  const month = Number.parseInt(match[2] ?? "", 10);
  const day = Number.parseInt(match[3] ?? "", 10);
  if (month < 1 || month > 12 || day < 1 || day > monthDays(year, month)) return undefined;
  return { year, month, day };
}

export function parseTime(time: string): { hour: number; minute: number } | undefined {
  const match = /^(\d{2}):(\d{2})$/.exec(time);
  if (!match) return undefined;
  const hour = Number.parseInt(match[1] ?? "", 10);
  const minute = Number.parseInt(match[2] ?? "", 10);
  if (hour > 23 || minute > 59) return undefined;
  return { hour, minute };
}

export function isIsoInstant(value: string): boolean {
  return typeof value === "string" && !Number.isNaN(Date.parse(value)) && value.includes("T");
}
