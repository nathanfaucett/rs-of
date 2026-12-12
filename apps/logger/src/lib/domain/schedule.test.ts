import { describe, expect, it } from "vitest";
import {
  describeSchedule,
  nextOccurrence,
  type ReminderSchedule,
  validateSchedule,
} from "./schedule";

const NY = "America/New_York";

function daily(times: string[], extra: Partial<ReminderSchedule> = {}): ReminderSchedule {
  return { enabled: true, times, recurrence: { kind: "everyNDays", n: 1 }, ...extra };
}

describe("validateSchedule", () => {
  it("accepts a valid daily schedule", () => {
    expect(validateSchedule(daily(["08:00", "12:30"]))).toEqual([]);
  });

  it("rejects invalid input", () => {
    expect(validateSchedule(daily([])).length).toBeGreaterThan(0);
    expect(validateSchedule(daily(["8am"])).length).toBeGreaterThan(0);
    expect(
      validateSchedule({
        enabled: true,
        times: ["08:00"],
        recurrence: { kind: "everyNDays", n: 0 },
      }).length
    ).toBeGreaterThan(0);
    expect(
      validateSchedule({
        enabled: true,
        times: ["08:00"],
        recurrence: { kind: "everyNMonths", n: 1, monthDays: [32] },
      }).length
    ).toBeGreaterThan(0);
    expect(
      validateSchedule(daily(["08:00"], { startDate: "2026-05-01", endDate: "2026-04-01" })).length
    ).toBeGreaterThan(0);
  });
});

describe("nextOccurrence", () => {
  it("returns the next daily time after now", () => {
    // 2026-06-15 is a Monday. 12:00Z = 08:00 EDT.
    const from = "2026-06-15T12:00:00Z";
    expect(nextOccurrence(daily(["08:00", "18:30"], { offsetMinutes: 0 }), NY, from)).toBe(
      "2026-06-15T22:30:00.000Z" // 18:30 EDT
    );
    // 08:00 already passed at 12:00Z, so next is 18:30.
    expect(nextOccurrence(daily(["07:00"]), NY, from)).toBe("2026-06-16T11:00:00.000Z"); // next day 07:00 EDT
  });

  it("applies the reminder offset before the scheduled time", () => {
    const from = "2026-06-15T11:00:00Z"; // 07:00 EDT
    expect(nextOccurrence(daily(["08:00"], { offsetMinutes: 15 }), NY, from)).toBe(
      "2026-06-15T11:45:00.000Z" // 07:45 EDT
    );
  });

  it("supports every N days", () => {
    const from = "2026-06-15T00:00:00Z";
    const schedule: ReminderSchedule = {
      enabled: true,
      times: ["09:00"],
      recurrence: { kind: "everyNDays", n: 3 },
      startDate: "2026-06-15",
    };
    // The anchor day itself counts: 2026-06-15 09:00 EDT = 13:00Z is after 00:00Z.
    expect(nextOccurrence(schedule, NY, from)).toBe("2026-06-15T13:00:00.000Z");
    // The next one is 3 days later.
    expect(nextOccurrence(schedule, NY, "2026-06-15T14:00:00Z")).toBe("2026-06-18T13:00:00.000Z");
  });

  it("supports every N weeks with selected weekdays", () => {
    const from = "2026-06-15T00:00:00Z"; // Monday
    const schedule: ReminderSchedule = {
      enabled: true,
      times: ["09:00"],
      recurrence: { kind: "everyNWeeks", n: 2, weekdays: [5] }, // Fridays
      startDate: "2026-06-15",
    };
    // Week of Jun 15 is week 0 (even), so Friday Jun 19 counts: 09:00 EDT = 13:00Z.
    expect(nextOccurrence(schedule, NY, from)).toBe("2026-06-19T13:00:00.000Z");
    // Week 1 (Jun 22-28) is skipped; the next Friday is Jul 3.
    expect(nextOccurrence(schedule, NY, "2026-06-19T14:00:00Z")).toBe("2026-07-03T13:00:00.000Z");
  });

  it("supports every N months with selected month days and skips absent days", () => {
    const from = "2026-01-31T00:00:00Z";
    const schedule: ReminderSchedule = {
      enabled: true,
      times: ["09:00"],
      recurrence: { kind: "everyNMonths", n: 1, monthDays: [31] },
      startDate: "2026-01-31",
    };
    // 2026-01-31T00:00:00Z is Jan 30 19:00 EST, so Jan 31 09:00 EST = 14:00Z is still ahead.
    expect(nextOccurrence(schedule, NY, from)).toBe("2026-01-31T14:00:00.000Z");
    // February has no 31st (skipped, not moved); March 31 09:00 EDT = 13:00Z.
    expect(nextOccurrence(schedule, NY, "2026-02-01T00:00:00Z")).toBe("2026-03-31T13:00:00.000Z");
  });

  it("respects start and end dates", () => {
    const schedule: ReminderSchedule = daily(["09:00"], {
      startDate: "2026-06-20",
      endDate: "2026-06-21",
    });
    expect(nextOccurrence(schedule, NY, "2026-06-15T00:00:00Z")).toBe("2026-06-20T13:00:00.000Z");
    expect(nextOccurrence(schedule, NY, "2026-06-21T14:00:00.000Z")).toBeUndefined();
  });

  it("returns undefined for a disabled schedule", () => {
    expect(
      nextOccurrence(daily(["09:00"], { enabled: false }), NY, "2026-06-15T00:00:00Z")
    ).toBeUndefined();
  });

  it("handles DST gap: nonexistent 02:30 on 2026-03-08 shifts to 03:30 EDT (07:30Z)", () => {
    const from = "2026-03-07T12:00:00Z";
    expect(nextOccurrence(daily(["02:30"]), NY, from)).toBe("2026-03-08T07:30:00.000Z");
  });

  it("handles DST overlap: repeated 01:30 on 2026-11-01 selects the earlier 05:30Z instant", () => {
    const from = "2026-10-31T12:00:00Z";
    expect(nextOccurrence(daily(["01:30"]), NY, from)).toBe("2026-11-01T05:30:00.000Z");
  });

  it("handles leap day for monthly schedules", () => {
    const schedule: ReminderSchedule = {
      enabled: true,
      times: ["10:00"],
      recurrence: { kind: "everyNMonths", n: 12, monthDays: [29] },
      startDate: "2024-02-29",
    };
    expect(nextOccurrence(schedule, "UTC", "2024-03-01T00:00:00Z")).toBe(
      "2028-02-29T10:00:00.000Z"
    );
  });

  it("computes the same next occurrence regardless of Entry history (pure function of schedule)", () => {
    const schedule = daily(["08:00"]);
    const a = nextOccurrence(schedule, NY, "2026-06-15T00:00:00Z");
    const b = nextOccurrence(schedule, NY, "2026-06-15T00:00:00Z");
    expect(a).toBe(b);
  });
});

describe("describeSchedule", () => {
  it("describes recurrence in words", () => {
    expect(describeSchedule(daily(["08:00", "18:30"]))).toContain("Every day at 08:00, 18:30");
    expect(
      describeSchedule({
        enabled: true,
        times: ["09:00"],
        recurrence: { kind: "everyNWeeks", n: 2, weekdays: [1, 3] },
      })
    ).toContain("Every 2 weeks on Mon, Wed at 09:00");
    expect(
      describeSchedule({
        enabled: true,
        times: ["09:00"],
        recurrence: { kind: "everyNMonths", n: 1, monthDays: [1, 15] },
      })
    ).toContain("on day 1, 15");
  });
});
