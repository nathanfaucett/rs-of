import { FormField, type FormFieldContext, Input, Textarea } from "@ofsdk/ui";
import { createRawSnippet, flushSync, mount, tick, unmount } from "svelte";
import { SvelteMap } from "svelte/reactivity";
import { afterEach, assert, expect, it, vi } from "vitest";
import PasswordInput from "./PasswordInput.svelte";
import ProtectedValue from "./ProtectedValue.svelte";

const secret = "synthetic-private-value";
const target = document.createElement("div");
let components: ReturnType<typeof mount>[] = [];

afterEach(async () => {
  for (const component of components) await unmount(component);
  components = [];
  target.remove();
  vi.restoreAllMocks();
});

function field(id: string, label: string) {
  components.push(
    mount(FormField, {
      target,
      props: {
        id,
        label,
        required: true,
        description: `Help for ${label}`,
        issues: [{ message: `Issue for ${label}` }],
        children: createRawSnippet<[FormFieldContext]>((control) => ({
          render: () => "<div></div>",
          setup: (element) => {
            const input = mount(PasswordInput, {
              target: element,
              props: { ...control(), label, value: secret },
            });
            return () => {
              void unmount(input);
            };
          },
        })),
      },
    })
  );
}

function button(name: string) {
  const result = [...target.querySelectorAll("button")].find(
    (element) => (element.getAttribute("aria-label") ?? element.textContent?.trim()) === name
  );
  if (!result) throw new Error(`Missing button: ${name}`);
  return result;
}

/** The live region is present before a copy, so a screen reader announces the change. */
function feedback(label: string) {
  return button(`Copy ${label}`).parentElement?.querySelector("[aria-live]")?.textContent;
}

it("gives each protected control an exact label, unique descriptions, and independent reveal", () => {
  document.body.append(target);
  field("first", "Password");
  field("second", "Confirm password");
  flushSync();
  const inputs = [...target.querySelectorAll("input")];
  expect(inputs.map((input) => input.labels?.[0]?.textContent?.trim())).toEqual([
    "Password",
    "Confirm password",
  ]);
  const ids = inputs.flatMap((input) => input.getAttribute("aria-describedby")?.split(" ") ?? []);
  expect(new Set(ids).size).toBe(4);
  expect(ids.map((id) => document.getElementById(id)?.textContent?.trim())).toEqual([
    "Help for Password",
    "Issue for Password",
    "Help for Confirm password",
    "Issue for Confirm password",
  ]);
  expect(inputs.map((input) => input.type)).toEqual(["password", "password"]);
  expect(button("Show Password").getAttribute("aria-pressed")).toBe("false");
  button("Show Password").click();
  flushSync();
  expect(inputs.map((input) => input.type)).toEqual(["text", "password"]);
  expect(button("Hide Password").getAttribute("aria-pressed")).toBe("true");
});

it("reports clipboard denial and success without leaking the value or exception", async () => {
  document.body.append(target);
  field("password", "Password");
  components.push(
    mount(ProtectedValue, { target, props: { label: "History password", value: secret } })
  );
  flushSync();
  expect(feedback("Password")).toBe("");
  expect(feedback("History password")).toBe("");
  const write = vi
    .spyOn(navigator.clipboard, "writeText")
    .mockRejectedValueOnce(new Error("PRIVATE-CLIPBOARD-ERROR"))
    .mockResolvedValueOnce();

  button("Copy Password").click();
  await expect.poll(() => feedback("Password")).toContain("Copy failed.");
  button("Copy History password").click();
  await expect.poll(() => feedback("History password")).toContain("Copied.");
  expect(write.mock.calls).toEqual([[secret], [secret]]);
  expect(target.textContent).not.toContain(secret);
  expect(target.textContent).not.toContain("PRIVATE-CLIPBOARD-ERROR");
});

it.each([Input, Textarea])(
  "shows a bound value that changes after the User types",
  async (Control) => {
    document.body.append(target);
    const bound = new SvelteMap([["value", ""]]);
    components.push(
      mount(Control, {
        target,
        props: {
          get value() {
            return bound.get("value") ?? "";
          },
          set value(next) {
            bound.set("value", next ?? "");
          },
        },
      })
    );
    await tick();
    const input = target.querySelector<HTMLInputElement | HTMLTextAreaElement>("input, textarea");
    assert(input);
    input.value = "typed-value";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    await tick();
    expect(bound.get("value")).toBe("typed-value");
    bound.set("value", "generated-value");
    await tick();
    expect(input.value).toBe("generated-value");
  }
);
