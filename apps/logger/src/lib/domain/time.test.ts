import { describe, expect, it } from "vitest";
import {
  addDays,
  dateString,
  daysBetween,
  formatDayOfInstant,
  formatInstant,
  formatTimeOfInstant,
  isValidTimeZone,
  monthDays,
  offsetMinutesAt,
  parseDate,
  parseTime,
  startOfWeek,
  wallDate,
  wallParts,
  wallToInstant,
} from "./time";

describe("wallParts / wallDate", () => {
  it("derives wall date in a named zone", () => {
    // 2026-03-08T06:30:00Z is 01:30 in New York (EST) and 08:30 in Tokyo.
    expect(wallDate("America/New_York", Date.parse("2026-03-08T06:30:00Z"))).toBe("2026-03-08");
    expect(wallDate("Asia/Tokyo", Date.parse("2026-03-08T06:30:00Z"))).toBe("2026-03-08");
    expect(wallDate("America/New_York", Date.parse("2026-03-09T03:30:00Z"))).toBe("2026-03-08");
  });

  it("reports weekday", () => {
    // 2026-03-08 is a Sunday.
    expect(wallParts("UTC", Date.parse("2026-03-08T12:00:00Z")).weekday).toBe(0);
    expect(wallParts("UTC", Date.parse("2026-03-09T12:00:00Z")).weekday).toBe(1);
  });
});

describe("wallToInstant", () => {
  it("resolves a normal wall time", () => {
    // 2026-06-15 12:00 in New York (EDT, UTC-4) is 16:00Z.
    expect(new Date(wallToInstant("America/New_York", 2026, 6, 15, 12, 0)).toISOString()).toBe(
      "2026-06-15T16:00:00.000Z"
    );
  });

  it("shifts a nonexistent DST-gap time forward by the gap", () => {
    // 2026-03-08 02:30 does not exist in America/New_York (spring forward 02:00 -> 03:00).
    // Shifted forward by the 1-hour gap: 03:30 EDT = 07:30Z.
    expect(new Date(wallToInstant("America/New_York", 2026, 3, 8, 2, 30)).toISOString()).toBe(
      "2026-03-08T07:30:00.000Z"
    );
  });

  it("selects the earlier instant for a repeated DST-overlap time", () => {
    // 2026-11-01 01:30 occurs twice in America/New_York: 05:30Z (EDT) and 06:30Z (EST).
    // The earlier instant is 05:30Z.
    expect(new Date(wallToInstant("America/New_York", 2026, 11, 1, 1, 30)).toISOString()).toBe(
      "2026-11-01T05:30:00.000Z"
    );
  });

  it("round-trips wall times outside DST transitions", () => {
    const instant = wallToInstant("Europe/Berlin", 2026, 1, 15, 9, 45);
    const wall = wallParts("Europe/Berlin", instant);
    expect(dateString(wall.year, wall.month, wall.day)).toBe("2026-01-15");
    expect(`${wall.hour}:${wall.minute}`).toBe("9:45");
  });
});

describe("instant labels", () => {
  it("formats a full instant, a day, and a time in the Log zone", () => {
    // 2026-01-15T20:34:00Z is 3:34 PM in New York (EST) and 5:34 AM the next day in Tokyo.
    expect(formatInstant("America/New_York", "2026-01-15T20:34:00Z")).toBe("Jan 15, 2026, 3:34 PM");
    expect(formatDayOfInstant("America/New_York", "2026-01-15T20:34:00Z")).toBe(
      "Thu, Jan 15, 2026"
    );
    expect(formatTimeOfInstant("America/New_York", "2026-01-15T20:34:00Z")).toBe("3:34 PM");
    expect(formatDayOfInstant("Asia/Tokyo", "2026-01-15T20:34:00Z")).toBe("Fri, Jan 16, 2026");
  });

  it("returns the input when the instant is not parseable", () => {
    expect(formatInstant("UTC", "not-an-instant")).toBe("not-an-instant");
    expect(formatDayOfInstant("UTC", "not-an-instant")).toBe("not-an-instant");
    expect(formatTimeOfInstant("UTC", "not-an-instant")).toBe("not-an-instant");
  });
});

describe("offsetMinutesAt", () => {
  it("tracks DST offsets", () => {
    expect(offsetMinutesAt("America/New_York", Date.parse("2026-01-15T12:00:00Z"))).toBe(-300);
    expect(offsetMinutesAt("America/New_York", Date.parse("2026-07-15T12:00:00Z"))).toBe(-240);
  });
});

describe("calendar helpers", () => {
  it("startOfWeek honors the first weekday", () => {
    // 2026-03-11 is a Wednesday.
    expect(startOfWeek("2026-03-11", 1)).toBe("2026-03-09"); // Monday
    expect(startOfWeek("2026-03-11", 0)).toBe("2026-03-08"); // Sunday
    expect(startOfWeek("2026-03-08", 1)).toBe("2026-03-02"); // Sunday belongs to the Monday-start week
  });

  it("addDays and daysBetween agree", () => {
    expect(addDays("2026-02-27", 3)).toBe("2026-03-02");
    expect(daysBetween("2026-02-27", "2026-03-02")).toBe(3);
    expect(daysBetween("2024-02-28", "2024-03-01")).toBe(2); // leap year
  });

  it("monthDays handles leap years", () => {
    expect(monthDays(2024, 2)).toBe(29);
    expect(monthDays(2026, 2)).toBe(28);
    expect(monthDays(2026, 4)).toBe(30);
  });

  it("parseDate and parseTime validate strictly", () => {
    expect(parseDate("2026-02-29")).toBeUndefined();
    expect(parseDate("2024-02-29")).toEqual({ year: 2024, month: 2, day: 29 });
    expect(parseTime("24:00")).toBeUndefined();
    expect(parseTime("07:05")).toEqual({ hour: 7, minute: 5 });
  });

  it("isValidTimeZone", () => {
    expect(isValidTimeZone("Europe/Berlin")).toBe(true);
    expect(isValidTimeZone("Not/AZone")).toBe(false);
  });
});
