export type LoginForm = {
  form: HTMLFormElement;
  username: HTMLInputElement | null;
  password: HTMLInputElement;
};

export function detectLoginForms(doc: Document): LoginForm[] {
  const usable = (field: HTMLInputElement) =>
    !field.matches(":disabled, [readonly]") &&
    !field.closest("[hidden], [inert]") &&
    (!doc.defaultView ||
      field.checkVisibility({ visibilityProperty: true, opacityProperty: true }));
  const hints = (field: HTMLInputElement) => field.autocomplete.toLowerCase().split(/\s+/);

  const byForm = new Map<HTMLFormElement, HTMLInputElement[]>();
  for (const input of doc.querySelectorAll("input")) {
    if (!input.form || !usable(input)) continue;
    const fields = byForm.get(input.form);
    if (fields) fields.push(input);
    else byForm.set(input.form, [input]);
  }
  return Array.from(byForm, ([form, inputs]) => ({ form, inputs })).flatMap(({ form, inputs }) => {
    const passwords = inputs.filter(
      (field) => field.type === "password" && !hints(field).includes("new-password")
    );
    const password =
      passwords.find((field) => hints(field).includes("current-password")) ??
      (passwords.length === 1 ? passwords[0] : undefined);
    if (!password) return [];
    const candidates = inputs
      .slice(0, inputs.indexOf(password))
      .filter((field) => ["text", "email", "tel"].includes(field.type));
    const username =
      candidates.find((field) => hints(field).includes("username")) ??
      candidates.find((field) => /user|login|email/i.test(`${field.name} ${field.id}`)) ??
      candidates.at(-1) ??
      null;
    return [{ form, username, password }];
  });
}
