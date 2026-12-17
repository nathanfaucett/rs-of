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

describe("built-in templates", () => {
  it("exposes all five templates", () => {
    expect(templates.map((template) => template.id).sort()).toEqual([
      "bowel-movements",
      "diary",
      "kick-counts",
      "meals",
      "walks",
    ]);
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
