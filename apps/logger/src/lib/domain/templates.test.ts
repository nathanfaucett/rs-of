import { describe, expect, it } from "vitest";
import { validateEntry } from "./entry";
import type { Field } from "./fields";
import { validateLog } from "./log";
import { getTemplate, instantiateTemplate, type TemplateDefinition, templates } from "./templates";

const now = "2026-06-15T12:00:00.000Z";

function mustGetTemplate(id: string): TemplateDefinition {
  const template = getTemplate(id);
  if (!template) throw new Error(`Missing built-in template "${id}".`);
  return template;
}

function mustGetField(fields: readonly Field[], label: string): Field {
  const field = fields.find((entry) => entry.label === label);
  if (!field) throw new Error(`Missing field "${label}".`);
  return field;
}

function nestedIds(fields: readonly Field[]): string[] {
  return fields.flatMap((field) => {
    if (field.config.kind === "singleSelect" || field.config.kind === "multiSelect") {
      return field.config.options.map((option) => option.id);
    }
    if (field.config.kind === "number") {
      const unit = field.config.number.unit;
      if (unit.kind === "fixed") return [unit.unit.id];
      if (unit.kind === "selectable") return unit.units.map((entry) => entry.id);
    }
    return [];
  });
}

describe("built-in templates", () => {
  it("exposes all six templates", () => {
    expect(templates.map((template) => template.id).sort()).toEqual([
      "bowel-movements",
      "diary",
      "kick-counts",
      "meals",
      "sick-tracker",
      "walks",
    ]);
  });

  it("builds a complete, independent Sick Baby Log with deterministic configuration", () => {
    const template = mustGetTemplate("sick-tracker");
    expect(template.configuration).toEqual([
      {
        id: "patient",
        label: "Patient",
        defaultOptionId: "baby",
        options: [
          { id: "baby", label: "Baby" },
          { id: "child", label: "Child" },
          { id: "adult", label: "Adult" },
        ],
      },
    ]);

    const { log, fields } = instantiateTemplate(template, now, "UTC");
    const fallback = instantiateTemplate(template, now, "UTC", { patient: "unknown" });
    expect(log.name).toBe("Sick Baby");
    expect(fallback.log.name).toBe("Sick Baby");
    expect(log.history).toEqual({ grouping: "day", firstWeekday: 1 });
    expect(log.schedule).toBeNull();
    expect(validateLog(log, fields)).toEqual([]);
    expect(fields.map((field) => field.label)).toEqual([
      "Temperature",
      "Temp taken",
      "Medicine",
      "Dose",
      "Diapers",
      "Liquids",
      "Liquid type",
      "Ate food?",
      "Notes",
    ]);
    expect(fields.every((field) => !field.required)).toBe(true);
    expect(validateEntry(fields, {})).toEqual({});

    const temperature = mustGetField(fields, "Temperature");
    expect(temperature.kind).toBe("number");
    if (temperature.config.kind === "number") {
      expect(temperature.config.number.mode).toBe("decimal");
      expect(temperature.config.number.unit.kind).toBe("selectable");
      if (temperature.config.number.unit.kind === "selectable") {
        expect(
          temperature.config.number.unit.units.map((unit) => [unit.label, unit.symbol])
        ).toEqual([
          ["Fahrenheit", "°F"],
          ["Celsius", "°C"],
        ]);
      }
    }

    const tempTaken = mustGetField(fields, "Temp taken");
    expect(tempTaken.config.kind).toBe("singleSelect");
    if (tempTaken.config.kind === "singleSelect") {
      expect(tempTaken.config.options.map((option) => option.label)).toEqual([
        "Rectal",
        "Armpit",
        "Forehead",
        "Ear",
      ]);
    }

    const medicine = mustGetField(fields, "Medicine");
    expect(medicine.config.kind).toBe("singleSelect");
    if (medicine.config.kind === "singleSelect") {
      expect(medicine.config.options.map((option) => option.label)).toEqual([
        "Acetaminophen (Tylenol)",
        "Ibuprofen (Advil, Motrin)",
        "Other",
      ]);
    }

    const dose = mustGetField(fields, "Dose");
    if (dose.config.kind === "number" && dose.config.number.unit.kind === "selectable") {
      expect(dose.config.number.mode).toBe("decimal");
      expect(dose.config.number.unit.units.map((unit) => [unit.label, unit.symbol])).toEqual([
        ["Milligrams", "mg"],
        ["Milliliters", "mL"],
      ]);
    } else {
      throw new Error("Dose must have selectable units.");
    }

    const diapers = mustGetField(fields, "Diapers");
    if (diapers.config.kind === "number" && diapers.config.number.unit.kind === "fixed") {
      expect(diapers.config.number.mode).toBe("integer");
      expect(diapers.config.number.min).toBe(0);
      expect(diapers.config.number.unit.unit.label).toBe("diapers");
      expect(
        validateEntry(fields, {
          [diapers.id]: {
            kind: "number",
            amount: "-1",
            unitId: diapers.config.number.unit.unit.id,
          },
        })[diapers.id]
      ).toContain("Must be at least 0.");
      expect(
        validateEntry(fields, {
          [diapers.id]: {
            kind: "number",
            amount: "1.5",
            unitId: diapers.config.number.unit.unit.id,
          },
        })[diapers.id]
      ).toContain("This field only accepts whole numbers.");
    } else {
      throw new Error("Diapers must be an integer with a fixed unit.");
    }

    const liquids = mustGetField(fields, "Liquids");
    if (liquids.config.kind === "number" && liquids.config.number.unit.kind === "selectable") {
      expect(liquids.config.number.mode).toBe("decimal");
      expect(liquids.config.number.unit.units.map((unit) => [unit.label, unit.symbol])).toEqual([
        ["Milliliters", "mL"],
        ["Fluid ounces", "fl oz"],
      ]);
    } else {
      throw new Error("Liquids must have selectable units.");
    }

    const liquidType = mustGetField(fields, "Liquid type");
    if (liquidType.config.kind === "singleSelect") {
      expect(liquidType.config.options.map((option) => option.label)).toEqual([
        "Breast milk",
        "Formula",
        "Water",
        "Other",
      ]);
    } else {
      throw new Error("Liquid type must be a single choice.");
    }

    expect(mustGetField(fields, "Ate food?").config).toEqual({
      kind: "boolean",
      defaultValue: false,
    });
    expect(mustGetField(fields, "Notes").kind).toBe("shortText");

    expect(fallback.log.id).not.toBe(log.id);
    expect(new Set([...fields, ...fallback.fields].map((field) => field.id)).size).toBe(
      fields.length * 2
    );
    expect(new Set([...nestedIds(fields), ...nestedIds(fallback.fields)]).size).toBe(
      nestedIds(fields).length * 2
    );

    log.name = "Changed";
    mustGetField(fields, "Temperature").label = "Changed";
    const fresh = instantiateTemplate(template, now, "UTC");
    expect(fresh.log.name).toBe("Sick Baby");
    expect(mustGetField(fresh.fields, "Temperature").label).toBe("Temperature");
  });

  it("builds a complete, independent Sick Child Log", () => {
    const template = mustGetTemplate("sick-tracker");
    const { log, fields } = instantiateTemplate(template, now, "UTC", { patient: "child" });
    const again = instantiateTemplate(template, now, "UTC", { patient: "child" });

    expect(log.name).toBe("Sick Child");
    expect(log.history).toEqual({ grouping: "day", firstWeekday: 1 });
    expect(log.schedule).toBeNull();
    expect(validateLog(log, fields)).toEqual([]);
    expect(fields.map((field) => field.label)).toEqual([
      "Temperature",
      "Temp taken",
      "Medicine",
      "Dose",
      "Liquids",
      "Liquid type",
      "Ate food?",
      "Notes",
    ]);
    expect(fields.every((field) => !field.required)).toBe(true);
    expect(validateEntry(fields, {})).toEqual({});

    const tempTaken = mustGetField(fields, "Temp taken");
    if (tempTaken.config.kind === "singleSelect") {
      expect(tempTaken.config.options.map((option) => option.label)).toEqual([
        "Oral",
        "Ear",
        "Forehead",
        "Armpit",
      ]);
    } else {
      throw new Error("Temp taken must be a single choice.");
    }

    const liquidType = mustGetField(fields, "Liquid type");
    if (liquidType.config.kind === "singleSelect") {
      expect(liquidType.config.options.map((option) => option.label)).toEqual([
        "Water",
        "Milk",
        "Juice",
        "Other",
      ]);
    } else {
      throw new Error("Liquid type must be a single choice.");
    }

    for (const [label, units] of [
      [
        "Temperature",
        [
          ["Fahrenheit", "°F"],
          ["Celsius", "°C"],
        ],
      ],
      [
        "Dose",
        [
          ["Milligrams", "mg"],
          ["Milliliters", "mL"],
        ],
      ],
      [
        "Liquids",
        [
          ["Milliliters", "mL"],
          ["Fluid ounces", "fl oz"],
        ],
      ],
    ] as const) {
      const field = mustGetField(fields, label);
      if (field.config.kind === "number" && field.config.number.unit.kind === "selectable") {
        expect(field.config.number.mode).toBe("decimal");
        expect(field.config.number.unit.units.map((unit) => [unit.label, unit.symbol])).toEqual(
          units
        );
      } else {
        throw new Error(`${label} must have selectable units.`);
      }
    }

    const medicine = mustGetField(fields, "Medicine");
    if (medicine.config.kind === "singleSelect") {
      expect(medicine.config.options.map((option) => option.label)).toEqual([
        "Acetaminophen (Tylenol)",
        "Ibuprofen (Advil, Motrin)",
        "Other",
      ]);
    } else {
      throw new Error("Medicine must be a single choice.");
    }
    expect(mustGetField(fields, "Ate food?").config).toEqual({
      kind: "boolean",
      defaultValue: false,
    });
    expect(mustGetField(fields, "Notes").kind).toBe("shortText");

    expect(again.log.id).not.toBe(log.id);
    expect(new Set([...fields, ...again.fields].map((field) => field.id)).size).toBe(
      fields.length * 2
    );
    expect(new Set([...nestedIds(fields), ...nestedIds(again.fields)]).size).toBe(
      nestedIds(fields).length * 2
    );

    log.name = "Changed";
    mustGetField(fields, "Temperature").label = "Changed";
    const fresh = instantiateTemplate(template, now, "UTC", { patient: "child" });
    expect(fresh.log.name).toBe("Sick Child");
    expect(mustGetField(fresh.fields, "Temperature").label).toBe("Temperature");
  });

  it("builds a complete, independent Sick Adult Log", () => {
    const template = mustGetTemplate("sick-tracker");
    const { log, fields } = instantiateTemplate(template, now, "UTC", { patient: "adult" });
    const again = instantiateTemplate(template, now, "UTC", { patient: "adult" });

    expect(log.name).toBe("Sick Adult");
    expect(log.history).toEqual({ grouping: "day", firstWeekday: 1 });
    expect(log.schedule).toBeNull();
    expect(validateLog(log, fields)).toEqual([]);
    expect(fields.map((field) => field.label)).toEqual([
      "Temperature",
      "Temp taken",
      "Medicine",
      "Dose",
      "Liquids",
      "Ate food?",
      "Notes",
    ]);
    expect(fields.every((field) => !field.required)).toBe(true);
    expect(validateEntry(fields, {})).toEqual({});

    const tempTaken = mustGetField(fields, "Temp taken");
    if (tempTaken.config.kind === "singleSelect") {
      expect(tempTaken.config.options.map((option) => option.label)).toEqual([
        "Oral",
        "Ear",
        "Forehead",
      ]);
    } else {
      throw new Error("Temp taken must be a single choice.");
    }

    for (const [label, units] of [
      [
        "Temperature",
        [
          ["Fahrenheit", "°F"],
          ["Celsius", "°C"],
        ],
      ],
      [
        "Dose",
        [
          ["Milligrams", "mg"],
          ["Milliliters", "mL"],
        ],
      ],
      [
        "Liquids",
        [
          ["Milliliters", "mL"],
          ["Fluid ounces", "fl oz"],
        ],
      ],
    ] as const) {
      const field = mustGetField(fields, label);
      if (field.config.kind === "number" && field.config.number.unit.kind === "selectable") {
        expect(field.config.number.mode).toBe("decimal");
        expect(field.config.number.unit.units.map((unit) => [unit.label, unit.symbol])).toEqual(
          units
        );
      } else {
        throw new Error(`${label} must have selectable units.`);
      }
    }

    const medicine = mustGetField(fields, "Medicine");
    if (medicine.config.kind === "singleSelect") {
      expect(medicine.config.options.map((option) => option.label)).toEqual([
        "Acetaminophen (Tylenol)",
        "Ibuprofen (Advil, Motrin)",
        "Other",
      ]);
    } else {
      throw new Error("Medicine must be a single choice.");
    }
    expect(mustGetField(fields, "Ate food?").config).toEqual({
      kind: "boolean",
      defaultValue: false,
    });
    expect(mustGetField(fields, "Notes").kind).toBe("shortText");

    expect(again.log.id).not.toBe(log.id);
    expect(new Set([...fields, ...again.fields].map((field) => field.id)).size).toBe(
      fields.length * 2
    );
    expect(new Set([...nestedIds(fields), ...nestedIds(again.fields)]).size).toBe(
      nestedIds(fields).length * 2
    );

    log.name = "Changed";
    mustGetField(fields, "Temperature").label = "Changed";
    const fresh = instantiateTemplate(template, now, "UTC", { patient: "adult" });
    expect(fresh.log.name).toBe("Sick Adult");
    expect(mustGetField(fresh.fields, "Temperature").label).toBe("Temperature");
  });

  it("every template instantiates into a valid independent Log", () => {
    for (const template of templates) {
      const { log, fields } = instantiateTemplate(template, now, "America/New_York");
      expect(validateLog(log, fields)).toEqual([]);
      // Fresh identities per instantiation.
      const again = instantiateTemplate(template, now, "America/New_York");
      expect(again.log.id).not.toBe(log.id);
      expect(new Set([...fields, ...again.fields].map((field) => field.id)).size).toBe(
        fields.length * 2
      );
    }
  });

  it("every template reminder starts disabled", () => {
    for (const template of templates) {
      const { log } = instantiateTemplate(template, now);
      if (log.schedule) expect(log.schedule.enabled).toBe(false);
    }
    expect(mustGetTemplate("bowel-movements").build(now, "UTC").log.schedule).toBeNull();
  });

  it("meals requires an image and has three daily reminder times", () => {
    const { log, fields } = instantiateTemplate(mustGetTemplate("meals"), now);
    const image = fields.find((field) => field.kind === "image");
    expect(image?.required).toBe(true);
    expect(log.schedule?.times).toEqual(["08:00", "12:30", "18:30"]);
  });

  it("meals labels each entry by its time and needs no value for the label", () => {
    const { fields } = instantiateTemplate(mustGetTemplate("meals"), now);
    const meal = fields.find((field) => field.kind === "timeLabel");
    expect(meal?.label).toBe("Meal");
    if (meal?.config.kind === "timeLabel") {
      expect(meal.config.timeLabel.slots.map((slot) => slot.label)).toEqual([
        "Breakfast",
        "Snack (am)",
        "Lunch",
        "Snack (pm)",
        "Dinner",
        "Snack (evening)",
        "Late night",
      ]);
    }
    // The label is derived, so only the photo field can block a save.
    const issues = validateEntry(fields, {});
    expect(Object.keys(issues)).toEqual([fields.find((field) => field.kind === "image")?.id]);
    expect(Object.values(issues).flat()).toEqual(["Photo is required."]);
  });

  it("kick counts uses a required integer with a fixed kicks unit", () => {
    const { log, fields } = instantiateTemplate(mustGetTemplate("kick-counts"), now);
    expect(log.schedule?.times).toEqual(["21:00"]);
    const count = fields.find((field) => field.label === "Kicks");
    expect(count?.kind).toBe("number");
    expect(count?.required).toBe(true);
    if (count?.config.kind === "number") {
      expect(count.config.number.mode).toBe("integer");
      expect(count.config.number.unit.kind).toBe("fixed");
    }
    const issues = validateEntry(fields, {
      [count?.id ?? ""]: {
        kind: "number",
        amount: "2.5",
        unitId:
          count?.config.kind === "number" && count.config.number.unit.kind === "fixed"
            ? count.config.number.unit.unit.id
            : "",
      },
    });
    expect(
      Object.values(issues)
        .flat()
        .some((issue) => issue.includes("whole"))
    ).toBe(true);
  });

  it("walks distance and duration use selectable units", () => {
    const { fields } = instantiateTemplate(mustGetTemplate("walks"), now);
    for (const label of ["Distance", "Duration"]) {
      const field = fields.find((entry) => entry.label === label);
      expect(field?.config.kind).toBe("number");
      if (field?.config.kind === "number") expect(field.config.number.unit.kind).toBe("selectable");
    }
  });

  it("editing a created Log does not mutate the template", () => {
    const template = mustGetTemplate("diary");
    const { log, fields } = instantiateTemplate(template, now);
    log.name = "My journal";
    const firstField: Field | undefined = fields[0];
    if (!firstField) throw new Error("Diary template has no fields.");
    firstField.label = "Changed";
    const fresh = instantiateTemplate(template, now);
    expect(fresh.log.name).toBe("Diary");
    expect(fresh.fields[0]?.label).not.toBe("Changed");
  });
});
