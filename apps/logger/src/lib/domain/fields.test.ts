import { describe, expect, it } from "vitest";
import {
  defaultValueFor,
  type Field,
  type FieldConfig,
  maxAttachmentsPerField,
  timeLabelFor,
  unitLabel,
  validateEntryValue,
  validateFieldDefinition,
} from "./fields";
import { newId } from "./ids";

function makeField(overrides: Partial<Field> & { config: FieldConfig }): Field {
  return {
    id: newId(),
    logId: "log-1",
    kind: overrides.config.kind,
    label: "Field",
    helpText: "",
    required: false,
    order: 0,
    archived: false,
    createdAt: "2026-01-01T00:00:00.000Z",
    updatedAt: "2026-01-01T00:00:00.000Z",
    ...overrides,
  };
}

describe("validateFieldDefinition", () => {
  it("accepts a valid number field with selectable units", () => {
    const field = makeField({
      kind: "number",
      config: {
        kind: "number",
        number: {
          mode: "decimal",
          min: 0,
          max: 100,
          step: 0.5,
          unit: {
            kind: "selectable",
            defaultUnitId: "km",
            units: [
              { id: "km", label: "Kilometers", symbol: "km" },
              { id: "mi", label: "Miles", symbol: "mi" },
            ],
          },
        },
      },
    });
    expect(validateFieldDefinition(field)).toEqual([]);
  });

  it("rejects min greater than max and non-positive step", () => {
    const field = makeField({
      config: {
        kind: "number",
        number: { mode: "integer", min: 10, max: 5, step: 0, unit: { kind: "none" } },
      },
    });
    const issues = validateFieldDefinition(field);
    expect(issues.some((issue) => issue.includes("minimum"))).toBe(true);
    expect(issues.some((issue) => issue.includes("step"))).toBe(true);
  });

  it("enforces the application-wide attachment count limit", () => {
    const field = makeField({
      config: { kind: "image", image: { minCount: 0, maxCount: maxAttachmentsPerField + 1 } },
    });
    expect(validateFieldDefinition(field).some((issue) => issue.includes("at most"))).toBe(true);
  });

  it("requires a label", () => {
    const field = makeField({ label: "  ", config: { kind: "boolean" } });
    expect(validateFieldDefinition(field).some((issue) => issue.includes("label"))).toBe(true);
  });

  it("accepts a time-label field with named slots", () => {
    const field = makeField({
      kind: "timeLabel",
      config: {
        kind: "timeLabel",
        timeLabel: {
          slots: [
            { label: "Breakfast", from: "07:00" },
            { label: "Lunch", from: "12:00" },
          ],
        },
      },
    });
    expect(validateFieldDefinition(field)).toEqual([]);
  });

  it("rejects a time-label field with no slot or an invalid start time", () => {
    const empty = makeField({
      kind: "timeLabel",
      config: { kind: "timeLabel", timeLabel: { slots: [] } },
    });
    expect(validateFieldDefinition(empty).some((issue) => issue.includes("at least one"))).toBe(
      true
    );
    const badTime = makeField({
      kind: "timeLabel",
      config: { kind: "timeLabel", timeLabel: { slots: [{ label: "Lunch", from: "25:00" }] } },
    });
    expect(validateFieldDefinition(badTime).some((issue) => issue.includes("valid time"))).toBe(
      true
    );
    const badName = makeField({
      kind: "timeLabel",
      config: { kind: "timeLabel", timeLabel: { slots: [{ label: " ", from: "12:00" }] } },
    });
    expect(validateFieldDefinition(badName).some((issue) => issue.includes("without a name"))).toBe(
      true
    );
  });
});

describe("timeLabelFor", () => {
  const field = makeField({
    kind: "timeLabel",
    config: {
      kind: "timeLabel",
      timeLabel: {
        slots: [
          { label: "Dinner", from: "18:00" },
          { label: "Breakfast", from: "07:00" },
          { label: "Lunch", from: "12:00" },
        ],
      },
    },
  });

  it("names the latest slot that starts at or before the local time", () => {
    // 12:00 UTC is 08:00 in New York (EDT) on 2026-06-15.
    expect(timeLabelFor(field, "America/New_York", "2026-06-15T12:00:00.000Z")).toBe("Breakfast");
    expect(timeLabelFor(field, "America/New_York", "2026-06-15T16:00:00.000Z")).toBe("Lunch");
    expect(timeLabelFor(field, "America/New_York", "2026-06-15T22:30:00.000Z")).toBe("Dinner");
  });

  it("gives a time before the first slot the last slot", () => {
    expect(timeLabelFor(field, "America/New_York", "2026-06-15T03:00:00.000Z")).toBe("Dinner");
  });

  it("gives a late-night meal its own slot", () => {
    const meals = makeField({
      kind: "timeLabel",
      config: {
        kind: "timeLabel",
        timeLabel: {
          slots: [
            { label: "Breakfast", from: "07:00" },
            { label: "Dinner", from: "18:00" },
            { label: "Snack (evening)", from: "21:00" },
            { label: "Late night", from: "23:00" },
          ],
        },
      },
    });
    // 03:30 UTC is 23:30 in New York; 05:30 UTC is 01:30, after midnight.
    expect(timeLabelFor(meals, "America/New_York", "2026-06-16T03:30:00.000Z")).toBe("Late night");
    expect(timeLabelFor(meals, "America/New_York", "2026-06-16T05:30:00.000Z")).toBe("Late night");
    expect(timeLabelFor(meals, "America/New_York", "2026-06-16T02:30:00.000Z")).toBe(
      "Snack (evening)"
    );
  });

  it("returns nothing without slots or with an unusable instant", () => {
    const empty = makeField({
      kind: "timeLabel",
      config: { kind: "timeLabel", timeLabel: { slots: [] } },
    });
    expect(timeLabelFor(empty, "UTC", "2026-06-15T12:00:00.000Z")).toBeUndefined();
    expect(timeLabelFor(field, "UTC", "not-an-instant")).toBeUndefined();
    expect(
      timeLabelFor(makeField({ config: { kind: "boolean" } }), "UTC", "2026-06-15T12:00:00.000Z")
    ).toBeUndefined();
  });
});

describe("validateEntryValue", () => {
  it("enforces required state", () => {
    const field = makeField({ required: true, config: { kind: "shortText" } });
    expect(validateEntryValue(field, undefined)).toEqual(["Field is required."]);
    expect(validateEntryValue(field, { kind: "shortText", text: "  " })).toEqual([
      "Field is required.",
    ]);
    expect(validateEntryValue(field, { kind: "shortText", text: "hi" })).toEqual([]);
  });

  it("validates integer mode, min, max, and step against the entered amount", () => {
    const field = makeField({
      config: {
        kind: "number",
        number: { mode: "integer", min: 0, max: 10, step: 2, unit: { kind: "none" } },
      },
    });
    expect(
      validateEntryValue(field, { kind: "number", amount: "3" }).some((i) => i.includes("steps"))
    ).toBe(true);
    expect(
      validateEntryValue(field, { kind: "number", amount: "2.5" }).some((i) => i.includes("whole"))
    ).toBe(true);
    expect(
      validateEntryValue(field, { kind: "number", amount: "12" }).some((i) => i.includes("at most"))
    ).toBe(true);
    expect(validateEntryValue(field, { kind: "number", amount: "4" })).toEqual([]);
  });

  it("stores amount and unit identity without conversion", () => {
    const field = makeField({
      config: {
        kind: "number",
        number: {
          mode: "decimal",
          unit: {
            kind: "selectable",
            defaultUnitId: "km",
            units: [
              { id: "km", label: "Kilometers" },
              { id: "mi", label: "Miles" },
            ],
          },
        },
      },
    });
    // 5 miles stays 5; no conversion to km.
    expect(validateEntryValue(field, { kind: "number", amount: "5", unitId: "mi" })).toEqual([]);
    expect(validateEntryValue(field, { kind: "number", amount: "5" })).toEqual([
      "Field needs a selected unit.",
    ]);
    expect(
      validateEntryValue(field, { kind: "number", amount: "5", unitId: "furlongs" }).length
    ).toBeGreaterThan(0);
  });

  it("fixed unit must match", () => {
    const field = makeField({
      config: {
        kind: "number",
        number: { mode: "integer", unit: { kind: "fixed", unit: { id: "kids", label: "kids" } } },
      },
    });
    expect(validateEntryValue(field, { kind: "number", amount: "2", unitId: "kids" })).toEqual([]);
    expect(
      validateEntryValue(field, { kind: "number", amount: "2", unitId: "adults" }).length
    ).toBeGreaterThan(0);
    expect(unitLabel(field, "kids")).toBe("kids");
  });

  it("archives options block new selection", () => {
    const field = makeField({
      config: {
        kind: "singleSelect",
        options: [
          { id: "a", label: "A", archived: false },
          { id: "b", label: "B", archived: true },
        ],
      },
    });
    expect(validateEntryValue(field, { kind: "singleSelect", optionId: "a" })).toEqual([]);
    expect(
      validateEntryValue(field, { kind: "singleSelect", optionId: "b" }).some((i) =>
        i.includes("archived")
      )
    ).toBe(true);
  });

  it("keeps unchanged archived choice values but blocks newly selected ones", () => {
    const field = makeField({
      config: {
        kind: "singleSelect",
        options: [
          { id: "a", label: "A", archived: false },
          { id: "b", label: "B", archived: true },
        ],
      },
    });
    expect(
      validateEntryValue(
        field,
        { kind: "singleSelect", optionId: "b" },
        {
          existingValue: { kind: "singleSelect", optionId: "b" },
        }
      )
    ).toEqual([]);
    expect(
      validateEntryValue(
        field,
        { kind: "singleSelect", optionId: "b" },
        {
          existingValue: { kind: "singleSelect", optionId: "a" },
        }
      ).some((issue) => issue.includes("archived"))
    ).toBe(true);
  });

  it("validates date, time, dateTime shapes", () => {
    expect(
      validateEntryValue(makeField({ config: { kind: "date" } }), {
        kind: "date",
        date: "2026-02-30",
      }).length
    ).toBeGreaterThan(0);
    expect(
      validateEntryValue(makeField({ config: { kind: "date" } }), {
        kind: "date",
        date: "2026-02-28",
      })
    ).toEqual([]);
    expect(
      validateEntryValue(makeField({ config: { kind: "time" } }), { kind: "time", time: "25:00" })
        .length
    ).toBeGreaterThan(0);
    expect(
      validateEntryValue(makeField({ config: { kind: "dateTime" } }), {
        kind: "dateTime",
        instant: "not a date",
      }).length
    ).toBeGreaterThan(0);
    expect(
      validateEntryValue(makeField({ config: { kind: "dateTime" } }), {
        kind: "dateTime",
        instant: "2026-03-08T10:00:00.000Z",
      })
    ).toEqual([]);
  });

  it("enforces image count limits", () => {
    const field = makeField({
      required: true,
      config: { kind: "image", image: { minCount: 1, maxCount: 2 } },
    });
    expect(validateEntryValue(field, { kind: "image", attachmentIds: [] })).toEqual([
      "Field needs at least 1 image.",
    ]);
    expect(validateEntryValue(field, { kind: "image", attachmentIds: ["a", "b", "c"] })).toEqual([
      "Field allows at most 2 images.",
    ]);
    expect(validateEntryValue(field, { kind: "image", attachmentIds: ["a"] })).toEqual([]);
  });

  it("rejects a value whose kind differs from the field", () => {
    const field = makeField({ config: { kind: "boolean" } });
    expect(
      validateEntryValue(field, { kind: "shortText", text: "x" }).some((i) =>
        i.includes("incompatible")
      )
    ).toBe(true);
  });
});

describe("defaultValueFor", () => {
  it("uses configured defaults for basic fields", () => {
    expect(
      defaultValueFor(
        makeField({ config: { kind: "shortText", defaultText: "Draft", maxLength: 10 } })
      )
    ).toEqual({ kind: "shortText", text: "Draft" });
    expect(
      defaultValueFor(makeField({ config: { kind: "multilineText", defaultText: "One\nTwo" } }))
    ).toEqual({ kind: "multilineText", text: "One\nTwo" });
    expect(defaultValueFor(makeField({ config: { kind: "boolean", defaultValue: true } }))).toEqual(
      { kind: "boolean", value: true }
    );
    expect(
      defaultValueFor(makeField({ config: { kind: "date", defaultDate: "2026-06-15" } }))
    ).toEqual({ kind: "date", date: "2026-06-15" });
    expect(defaultValueFor(makeField({ config: { kind: "time", defaultTime: "08:30" } }))).toEqual({
      kind: "time",
      time: "08:30",
    });
    expect(
      defaultValueFor(
        makeField({
          config: { kind: "dateTime", defaultInstant: "2026-06-15T09:45:00.000Z" },
        })
      )
    ).toEqual({ kind: "dateTime", instant: "2026-06-15T09:45:00.000Z" });
  });

  it("gives fixed and selectable unit defaults", () => {
    const fixed = makeField({
      config: {
        kind: "number",
        number: {
          mode: "integer",
          unit: { kind: "fixed", unit: { id: "kids", label: "kids" } },
          defaultAmount: "1",
        },
      },
    });
    expect(defaultValueFor(fixed)).toEqual({ kind: "number", amount: "1", unitId: "kids" });
    const selectable = makeField({
      config: {
        kind: "number",
        number: {
          mode: "decimal",
          unit: {
            kind: "selectable",
            defaultUnitId: "mi",
            units: [
              { id: "km", label: "km" },
              { id: "mi", label: "mi" },
            ],
          },
        },
      },
    });
    expect(defaultValueFor(selectable)).toEqual({ kind: "number", amount: "", unitId: "mi" });
  });
});
