/**
 * History grouping. Groups are derived from occurrence instants in the Log
 * time zone at query/presentation time; Entries and Summaries never store a
 * generated group identity. Changing grouping or time zone rewrites nothing.
 */

import { type Grouping, groupings } from "./log";
import {
  dateString,
  formatDayLabel,
  formatMonthLabel,
  startOfDayInstant,
  startOfWeek,
  wallDate,
  wallParts,
} from "./time";

export interface HistoryItem {
  id: string;
  kind: "entry" | "summary";
  occurredAt: string;
}

export interface HistoryGroup {
  key: string;
  label: string;
  startInstant: string;
  items: HistoryItem[];
}

function groupKey(
  grouping: Exclude<Grouping, "none">,
  timeZone: string,
  occurredAt: string,
  firstWeekday: number
): { key: string; startDate: string } | undefined {
  const ms = Date.parse(occurredAt);
  if (Number.isNaN(ms)) return undefined;
  const wall = wallParts(timeZone, ms);
  const date = wallDate(timeZone, ms);
  if (grouping === "day") {
    return { key: `day:${date}`, startDate: date };
  }
  if (grouping === "week") {
    const start = startOfWeek(date, firstWeekday);
    return { key: `week:${start}`, startDate: start };
  }
  return {
    key: `month:${wall.year}-${`${wall.month}`.padStart(2, "0")}`,
    startDate: dateString(wall.year, wall.month, 1),
  };
}

function groupLabel(grouping: Exclude<Grouping, "none">, timeZone: string, key: string): string {
  const [, value] = key.split(":");
  if (grouping === "day") return formatDayLabel(timeZone, value ?? "");
  if (grouping === "week") return `Week of ${formatDayLabel(timeZone, value ?? "")}`;
  const [year, month] = (value ?? "1970-01").split("-");
  return formatMonthLabel(
    timeZone,
    Number.parseInt(year ?? "1970", 10),
    Number.parseInt(month ?? "1", 10)
  );
}

/**
 * Group history items. Returns groups newest-first; items inside a group are
 * ordered by occurrence instant, newest first. With grouping "none" a single
 * chronological list is returned in one group keyed "all".
 */
export function groupHistory(
  items: readonly HistoryItem[],
  grouping: Grouping,
  timeZone: string,
  firstWeekday: number
): HistoryGroup[] {
  if (!groupings.includes(grouping)) throw new Error(`Unknown grouping "${grouping}".`);
  const sorted = [...items].sort((a, b) => Date.parse(b.occurredAt) - Date.parse(a.occurredAt));
  if (grouping === "none") {
    return [
      {
        key: "all",
        label: "All history",
        startInstant: sorted[0] ? sorted[0].occurredAt : new Date(0).toISOString(),
        items: sorted,
      },
    ];
  }
  const groups = new Map<string, HistoryGroup>();
  for (const item of sorted) {
    const info = groupKey(grouping, timeZone, item.occurredAt, firstWeekday);
    if (!info) continue;
    let group = groups.get(info.key);
    if (!group) {
      group = {
        key: info.key,
        label: groupLabel(grouping, timeZone, info.key),
        startInstant: new Date(startOfDayInstant(timeZone, info.startDate)).toISOString(),
        items: [],
      };
      groups.set(info.key, group);
    }
    group.items.push(item);
  }
  return [...groups.values()].sort(
    (a, b) => Date.parse(b.startInstant) - Date.parse(a.startInstant)
  );
}
