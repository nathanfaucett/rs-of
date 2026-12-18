/**
 * Built-in Templates. Templates are immutable built-in configuration data.
 * Creating a Log from a Template copies it with new stable identities; there
 * is no live link back to the Template. Every Template reminder starts
 * disabled and Template creation never requests notification permission.
 */

import type { Field, FieldConfig, TimeLabelSlot } from "./fields";
import { newId } from "./ids";
import type { Log, LogHistoryDefaults } from "./log";
import type { ReminderSchedule } from "./schedule";
import { browserTimeZone } from "./time";

export type TemplateConfiguration = Readonly<Record<string, string>>;

export interface TemplateConfigurationChoice {
  id: string;
  label: string;
  options: readonly { id: string; label: string }[];
  defaultOptionId: string;
}

export interface TemplateDefinition {
  id: string;
  name: string;
  description: string;
  configuration?: readonly TemplateConfigurationChoice[];
  build(
    now: string,
    timeZone: string,
    configuration?: TemplateConfiguration
  ): {
    log: Omit<Log, "id" | "fields">;
    fields: Omit<Field, "id" | "logId" | "createdAt" | "updatedAt">[];
  };
}

function textField(
  label: string,
  kind: "shortText" | "multilineText",
  required: boolean,
  order: number,
  helpText = ""
): Omit<Field, "id" | "logId" | "createdAt" | "updatedAt"> {
  const config: FieldConfig =
    kind === "shortText" ? { kind: "shortText" } : { kind: "multilineText" };
  return { kind, label, helpText, required, order, archived: false, config };
}

function numberField(
  label: string,
  order: number,
  config: FieldConfig & { kind: "number" },
  required: boolean,
  helpText = ""
): Omit<Field, "id" | "logId" | "createdAt" | "updatedAt"> {
  return { kind: "number", label, helpText, required, order, archived: false, config };
}

function singleSelectField(
  label: string,
  order: number,
  options: readonly { id: string; label: string }[],
  helpText = ""
): Omit<Field, "id" | "logId" | "createdAt" | "updatedAt"> {
  return {
    kind: "singleSelect",
    label,
    helpText,
    required: false,
    order,
    archived: false,
    config: {
      kind: "singleSelect",
      options: options.map((option) => ({ ...option, archived: false })),
    },
  };
}

function selectedOptionId(
  choice: TemplateConfigurationChoice,
  selected: TemplateConfiguration | undefined
): string {
  const selectedId = selected?.[choice.id];
  return choice.options.some((option) => option.id === selectedId)
    ? (selectedId ?? choice.defaultOptionId)
    : choice.defaultOptionId;
}

function imageField(
  label: string,
  required: boolean,
  order: number,
  maxCount: number,
  minCount: number,
  helpText = ""
): Omit<Field, "id" | "logId" | "createdAt" | "updatedAt"> {
  const config: FieldConfig = { kind: "image", image: { minCount, maxCount } };
  return { kind: "image", label, helpText, required, order, archived: false, config };
}

function timeLabelField(
  label: string,
  order: number,
  slots: TimeLabelSlot[],
  helpText = ""
): Omit<Field, "id" | "logId" | "createdAt" | "updatedAt"> {
  const config: FieldConfig = { kind: "timeLabel", timeLabel: { slots } };
  return { kind: "timeLabel", label, helpText, required: false, order, archived: false, config };
}

function dailySchedule(times: string[]): ReminderSchedule {
  return {
    enabled: false,
    times,
    recurrence: { kind: "everyNDays", n: 1 },
  };
}

const diary: TemplateDefinition = {
  id: "diary",
  name: "Diary",
  description: "Multiline text entries with optional photos, grouped by day.",
  build(now, timeZone) {
    return {
      log: {
        name: "Diary",
        timeZone,
        history: { grouping: "day", firstWeekday: 1 } satisfies LogHistoryDefaults,
        schedule: dailySchedule(["20:00"]),
        createdAt: now,
        updatedAt: now,
      },
      fields: [
        textField("Entry", "multilineText", true, 0, "Write your diary entry."),
        imageField("Photos", false, 1, 4, 0, "Optional photos for this entry."),
      ],
    };
  },
};

const meals: TemplateDefinition = {
  id: "meals",
  name: "Meals",
  description:
    "Photo of each meal with optional notes; reminders for breakfast, lunch, and dinner.",
  build(now, timeZone) {
    return {
      log: {
        name: "Meals",
        timeZone,
        history: { grouping: "day", firstWeekday: 1 } satisfies LogHistoryDefaults,
        schedule: dailySchedule(["08:00", "12:30", "18:30"]),
        createdAt: now,
        updatedAt: now,
      },
      fields: [
        timeLabelField(
          "Meal",
          0,
          [
            { label: "Breakfast", from: "07:00" },
            { label: "Snack (am)", from: "10:00" },
            { label: "Lunch", from: "12:00" },
            { label: "Snack (pm)", from: "15:00" },
            { label: "Dinner", from: "18:00" },
            { label: "Snack (evening)", from: "21:00" },
            // A late-night snack and one after midnight are both late-night food.
            { label: "Late night", from: "23:00" },
          ],
          "The meal name comes from the time of the entry."
        ),
        imageField("Photo", true, 1, 1, 1, "A photo of the meal."),
        textField("Notes", "shortText", false, 2, "Optional notes about the meal."),
      ],
    };
  },
};

const walks: TemplateDefinition = {
  id: "walks",
  name: "Walks",
  description: "Distance, duration, notes, and photos for each walk.",
  build(now, timeZone) {
    return {
      log: {
        name: "Walks",
        timeZone,
        history: { grouping: "day", firstWeekday: 1 } satisfies LogHistoryDefaults,
        schedule: dailySchedule(["07:00"]),
        createdAt: now,
        updatedAt: now,
      },
      fields: [
        numberField(
          "Distance",
          0,
          {
            kind: "number",
            number: {
              mode: "decimal",
              min: 0,
              step: 0.01,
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
          false,
          "Distance in the unit you used; Logger never converts."
        ),
        numberField(
          "Duration",
          1,
          {
            kind: "number",
            number: {
              mode: "integer",
              min: 0,
              unit: {
                kind: "selectable",
                defaultUnitId: "min",
                units: [
                  { id: "min", label: "Minutes", symbol: "min" },
                  { id: "h", label: "Hours", symbol: "h" },
                ],
              },
            },
          },
          false,
          "Duration in minutes or hours; the entered amount is kept as-is."
        ),
        textField("Notes", "multilineText", false, 2),
        imageField("Photos", false, 3, 4, 0),
      ],
    };
  },
};

const kickCounts: TemplateDefinition = {
  id: "kick-counts",
  name: "Kick Counts",
  description: "Count your baby's kicks at night during pregnancy.",
  build(now, timeZone) {
    return {
      log: {
        name: "Kick Counts",
        timeZone,
        history: { grouping: "day", firstWeekday: 1 } satisfies LogHistoryDefaults,
        schedule: dailySchedule(["21:00"]),
        createdAt: now,
        updatedAt: now,
      },
      fields: [
        numberField(
          "Kicks",
          0,
          {
            kind: "number",
            number: {
              mode: "integer",
              min: 0,
              step: 1,
              unit: { kind: "fixed", unit: { id: "kicks", label: "kicks", symbol: "kicks" } },
            },
          },
          true,
          "Whole number of kicks."
        ),
        textField("Notes", "shortText", false, 1),
      ],
    };
  },
};

const bowelMovements: TemplateDefinition = {
  id: "bowel-movements",
  name: "Bowel Movements",
  description: "A photo and description for each record.",
  build(now, timeZone) {
    return {
      log: {
        name: "Bowel Movements",
        timeZone,
        history: { grouping: "day", firstWeekday: 1 } satisfies LogHistoryDefaults,
        schedule: null,
        createdAt: now,
        updatedAt: now,
      },
      fields: [
        imageField("Photo", true, 0, 4, 1, "A photo for this record."),
        textField("Description", "shortText", false, 1),
      ],
    };
  },
};

const patientConfiguration: TemplateConfigurationChoice = {
  id: "patient",
  label: "Patient",
  options: [
    { id: "baby", label: "Baby" },
    { id: "child", label: "Child" },
    { id: "adult", label: "Adult" },
  ],
  defaultOptionId: "baby",
};

function sickTrackerLogName(patient: string): string {
  if (patient === "child") return "Sick Child";
  if (patient === "adult") return "Sick Adult";
  return "Sick Baby";
}

function sickTrackerTemperatureMethods(patient: string): { id: string; label: string }[] {
  if (patient === "baby") {
    return [
      { id: "rectal", label: "Rectal" },
      { id: "armpit", label: "Armpit" },
      { id: "forehead", label: "Forehead" },
      { id: "ear", label: "Ear" },
    ];
  }
  if (patient === "child") {
    return [
      { id: "oral", label: "Oral" },
      { id: "ear", label: "Ear" },
      { id: "forehead", label: "Forehead" },
      { id: "armpit", label: "Armpit" },
    ];
  }
  return [
    { id: "oral", label: "Oral" },
    { id: "ear", label: "Ear" },
    { id: "forehead", label: "Forehead" },
  ];
}

function buildSickTrackerFields(
  patient: string
): Omit<Field, "id" | "logId" | "createdAt" | "updatedAt">[] {
  const fields: Omit<Field, "id" | "logId" | "createdAt" | "updatedAt">[] = [
    numberField(
      "Temperature",
      0,
      {
        kind: "number",
        number: {
          mode: "decimal",
          unit: {
            kind: "selectable",
            defaultUnitId: "fahrenheit",
            units: [
              { id: "fahrenheit", label: "Fahrenheit", symbol: "°F" },
              { id: "celsius", label: "Celsius", symbol: "°C" },
            ],
          },
        },
      },
      false
    ),
    singleSelectField("Temp taken", 1, sickTrackerTemperatureMethods(patient)),
    singleSelectField(
      "Medicine",
      2,
      [
        { id: "acetaminophen", label: "Acetaminophen (Tylenol)" },
        { id: "ibuprofen", label: "Ibuprofen (Advil, Motrin)" },
        { id: "other", label: "Other" },
      ],
      "Use Notes for details about another medicine."
    ),
    numberField(
      "Dose",
      3,
      {
        kind: "number",
        number: {
          mode: "decimal",
          unit: {
            kind: "selectable",
            defaultUnitId: "milligrams",
            units: [
              { id: "milligrams", label: "Milligrams", symbol: "mg" },
              { id: "milliliters", label: "Milliliters", symbol: "mL" },
            ],
          },
        },
      },
      false
    ),
  ];

  if (patient === "baby") {
    fields.push(
      numberField(
        "Diapers",
        fields.length,
        {
          kind: "number",
          number: {
            mode: "integer",
            min: 0,
            step: 1,
            unit: {
              kind: "fixed",
              unit: { id: "diapers", label: "diapers", symbol: "diapers" },
            },
          },
        },
        false
      )
    );
  }

  fields.push(
    numberField(
      "Liquids",
      fields.length,
      {
        kind: "number",
        number: {
          mode: "decimal",
          unit: {
            kind: "selectable",
            defaultUnitId: "milliliters",
            units: [
              { id: "milliliters", label: "Milliliters", symbol: "mL" },
              { id: "fluid-ounces", label: "Fluid ounces", symbol: "fl oz" },
            ],
          },
        },
      },
      false
    )
  );

  if (patient !== "adult") {
    fields.push(
      singleSelectField(
        "Liquid type",
        fields.length,
        patient === "child"
          ? [
              { id: "water", label: "Water" },
              { id: "milk", label: "Milk" },
              { id: "juice", label: "Juice" },
              { id: "other", label: "Other" },
            ]
          : [
              { id: "breast-milk", label: "Breast milk" },
              { id: "formula", label: "Formula" },
              { id: "water", label: "Water" },
              { id: "other", label: "Other" },
            ]
      )
    );
  }

  fields.push(
    {
      kind: "boolean",
      label: "Ate food?",
      helpText: "",
      required: false,
      order: fields.length,
      archived: false,
      config: { kind: "boolean", defaultValue: false },
    },
    textField("Notes", "shortText", false, fields.length + 1)
  );
  return fields;
}

const sickTracker: TemplateDefinition = {
  id: "sick-tracker",
  name: "Sick Tracker",
  description: "Track fever care, medicine, liquids, food, and notes for a baby, child, or adult.",
  configuration: [patientConfiguration],
  build(now, timeZone, configuration) {
    const patient = selectedOptionId(patientConfiguration, configuration);
    return {
      log: {
        name: sickTrackerLogName(patient),
        timeZone,
        history: { grouping: "day", firstWeekday: 1 } satisfies LogHistoryDefaults,
        schedule: null,
        createdAt: now,
        updatedAt: now,
      },
      fields: buildSickTrackerFields(patient),
    };
  },
};

export const templates: readonly TemplateDefinition[] = [
  diary,
  meals,
  walks,
  kickCounts,
  bowelMovements,
  sickTracker,
];

export function getTemplate(id: string): TemplateDefinition | undefined {
  return templates.find((template) => template.id === id);
}

/**
 * Instantiate a Template as a new Log with fresh stable identities for the Log
 * and every field, unit, and option. The result is fully independent of the
 * Template.
 */
export function instantiateTemplate(
  template: TemplateDefinition,
  now: string,
  timeZone: string = browserTimeZone(),
  configuration?: TemplateConfiguration
): { log: Omit<Log, "id"> & { id: string }; fields: Field[] } {
  const { log, fields } = template.build(now, timeZone, configuration);
  const logId = newId();
  const fieldCopies: Field[] = fields.map((field) => {
    const id = newId();
    const copyConfig = structuredClone(field.config) as FieldConfig;
    if (copyConfig.kind === "number") {
      const unit = copyConfig.number.unit;
      if (unit.kind === "fixed") unit.unit = { ...unit.unit, id: newId() };
      if (unit.kind === "selectable") {
        unit.units = unit.units.map((entry) => ({ ...entry, id: newId() }));
        const firstUnitId: string | undefined = unit.units[0]?.id;
        unit.defaultUnitId = firstUnitId ?? unit.defaultUnitId;
      }
    }
    if (copyConfig.kind === "singleSelect" || copyConfig.kind === "multiSelect") {
      copyConfig.options = copyConfig.options.map((option) => ({ ...option, id: newId() }));
    }
    return { ...field, id, logId, config: copyConfig, createdAt: now, updatedAt: now };
  });
  return { log: { ...log, id: logId }, fields: fieldCopies };
}
