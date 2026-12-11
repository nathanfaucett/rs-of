/**
 * Conversions between ISO occurrence instants and `datetime-local` input
 * values expressed in a Log's IANA time zone. Occurrence instants are stored
 * unambiguously as UTC; only presentation converts.
 */

import { dateString, timeString, wallParts, wallToInstant } from "$lib/domain";

/** ISO instant -> "YYYY-MM-DDTHH:MM" in the given time zone. */
export function instantToLocalInput(timeZone: string, isoInstant: string): string {
  const ms = Date.parse(isoInstant);
  if (Number.isNaN(ms)) return "";
  const parts = wallParts(timeZone, ms);
  return `${dateString(parts.year, parts.month, parts.day)}T${timeString(parts.hour, parts.minute)}`;
}

/** "YYYY-MM-DDTHH:MM" in the given time zone -> ISO instant, or undefined. */
export function localInputToInstant(timeZone: string, value: string): string | undefined {
  const match = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})/.exec(value);
  if (!match) return undefined;
  const ms = wallToInstant(
    timeZone,
    Number.parseInt(match[1] ?? "", 10),
    Number.parseInt(match[2] ?? "", 10),
    Number.parseInt(match[3] ?? "", 10),
    Number.parseInt(match[4] ?? "", 10),
    Number.parseInt(match[5] ?? "", 10)
  );
  return new Date(ms).toISOString();
}
