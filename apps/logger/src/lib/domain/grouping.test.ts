import { describe, expect, it } from "vitest";
import { groupHistory, type HistoryItem } from "./grouping";

const NY = "America/New_York";

function item(id: string, occurredAt: string, kind: "entry" | "summary" = "entry"): HistoryItem {
  return { id, kind, occurredAt };
}

describe("groupHistory", () => {
  const items: HistoryItem[] = [
    item("a", "2026-03-08T05:00:00Z"), // Mar 8 00:00 EST (DST starts 07:00Z, so 05:00Z is still EST)
    item("b", "2026-03-08T10:00:00Z"), // Mar 8 06:00 EDT
    item("c", "2026-03-09T10:00:00Z"), // Mar 9
    item("d", "2026-03-15T10:00:00Z"), // Mar 15 (Sunday)
    item("s1", "2026-03-08T12:00:00Z", "summary"),
    item("e", "2026-03-08T10:00:00Z"), // identical timestamp to b
  ];

  it("ungrouped history is one chronological list ordered by occurrence", () => {
    const groups = groupHistory(items, "none", NY, 1);
    expect(groups).toHaveLength(1);
    const first = groups.at(0);
    expect(first?.items.map((entry) => entry.id)).toEqual(["d", "c", "s1", "b", "e", "a"]);
  });

  it("day grouping buckets by wall date in the Log zone", () => {
    const groups = groupHistory(items, "day", NY, 1);
    expect(groups.map((group) => group.key)).toEqual([
      "day:2026-03-15",
      "day:2026-03-09",
      "day:2026-03-08",
    ]);
    const day8 = groups.find((group) => group.key === "day:2026-03-08");
    expect(day8?.items.map((entry) => entry.id).sort()).toEqual(["a", "b", "e", "s1"]);
    // summaries appear with the group containing their instant
    expect(day8?.items.some((entry) => entry.kind === "summary")).toBe(true);
  });

  it("week grouping honors the configured first weekday", () => {
    // 2026-03-08 is Sunday, 2026-03-09..15 is the Monday-start week.
    const mondayFirst = groupHistory(items, "week", NY, 1);
    expect(mondayFirst.map((group) => group.key)).toEqual(["week:2026-03-09", "week:2026-03-02"]);
    // Sunday-first: Mar 8 (Sun) starts one week with Mar 9-14; Mar 15 (Sun) starts the next.
    const sundayFirst = groupHistory(items, "week", NY, 0);
    expect(sundayFirst.map((group) => group.key)).toEqual(["week:2026-03-15", "week:2026-03-08"]);
  });

  it("month grouping buckets by wall month", () => {
    const groups = groupHistory([...items, item("f", "2026-04-01T10:00:00Z")], "month", NY, 1);
    expect(groups.map((group) => group.key)).toEqual(["month:2026-04", "month:2026-03"]);
  });

  it("identical timestamps stay visible in every grouping", () => {
    for (const grouping of ["none", "day", "week", "month"] as const) {
      const groups = groupHistory(items, grouping, NY, 1);
      const all = groups.flatMap((group) => group.items);
      expect(all.filter((entry) => entry.id === "b" || entry.id === "e")).toHaveLength(2);
    }
  });

  it("multiple summaries in one group remain visible", () => {
    const groups = groupHistory(
      [
        item("s1", "2026-03-08T12:00:00Z", "summary"),
        item("s2", "2026-03-08T13:00:00Z", "summary"),
        item("a", "2026-03-08T05:00:00Z"),
      ],
      "day",
      NY,
      1
    );
    expect(groups).toHaveLength(1);
    const only = groups.at(0);
    expect(only?.items.filter((entry) => entry.kind === "summary")).toHaveLength(2);
  });
});
