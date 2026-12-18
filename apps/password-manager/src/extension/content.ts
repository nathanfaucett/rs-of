import { sendRequest } from "$lib/extension/client";
import { detectLoginForms, type LoginForm } from "./login-form";

const menus = new Map<HTMLFormElement, { fields: LoginForm; host: HTMLElement }>();
const sheet = new CSSStyleSheet();
sheet.replaceSync(`
  :host { all: initial; display: block; }
  section { color-scheme: light dark; display: inline-grid; gap: .35rem; padding: .5rem;
    border: 1px solid ButtonText; border-radius: .4rem; background: Canvas;
    color: CanvasText; font: 14px system-ui, sans-serif; }
  div:not([hidden]) { display: grid; gap: .35rem; }
  button { font: inherit; cursor: pointer; }
`);

function button(label: string, action: () => void): HTMLButtonElement {
  const element = document.createElement("button");
  element.type = "button";
  element.textContent = label;
  element.addEventListener("click", (event) => {
    if (event.isTrusted) action();
  });
  return element;
}

function describe(field: HTMLInputElement) {
  return {
    type: field.type as "text" | "email" | "tel" | "password",
    id: field.id.slice(0, 256),
    name: field.name.slice(0, 256),
    autocomplete: field.autocomplete.slice(0, 256),
  };
}

function descriptors({ username, password }: LoginForm) {
  return { username: username ? describe(username) : null, password: describe(password) };
}

function sameFields(a: LoginForm, b: LoginForm) {
  return a.form === b.form && a.username === b.username && a.password === b.password;
}

function current(fields: LoginForm, url: string): boolean {
  return (
    location.href === url && detectLoginForms(document).some((pair) => sameFields(pair, fields))
  );
}

function setValue(field: HTMLInputElement, value: string): void {
  field.value = value;
  field.dispatchEvent(new Event("input", { bubbles: true, composed: true }));
  field.dispatchEvent(new Event("change", { bubbles: true }));
}

function canSubmit(form: HTMLFormElement): boolean {
  const action = URL.parse(form.getAttribute("action") || location.href, document.baseURI);
  const target =
    form.getAttribute("target") || document.querySelector("base[target]")?.getAttribute("target");
  return (
    action?.origin === location.origin &&
    !action.username &&
    !action.password &&
    form.getAttribute("method")?.toLowerCase() === "post" &&
    (!target || target === "_self")
  );
}

function mount(fields: LoginForm): HTMLElement {
  const host = document.createElement("of-password-manager-fill");
  const root = host.attachShadow({ mode: "closed", delegatesFocus: true });
  root.adoptedStyleSheets = [sheet];
  const box = document.createElement("section");
  const options = document.createElement("div");
  options.hidden = true;
  const toggle = button("Password Manager", () => {
    options.hidden = !options.hidden;
    toggle.setAttribute("aria-expanded", String(!options.hidden));
    if (!options.hidden) void showMatches();
    else options.replaceChildren();
  });
  toggle.setAttribute("aria-expanded", "false");
  box.append(toggle, options);
  root.append(box);

  async function showMatches() {
    const pageUrl = location.href;
    options.textContent = "Checking for logins…";
    try {
      const result = await sendRequest({
        type: "autofill:matches",
        pageUrl,
        fields: descriptors(fields),
      });
      if (!current(fields, pageUrl) || options.hidden) return;
      if (result.locked || !result.items.length) {
        options.textContent = result.locked
          ? "Unlock your vault in the extension popup."
          : "No matching logins.";
        return;
      }
      options.replaceChildren(
        ...result.items.map(({ id, name, username }) =>
          button(username ? `${name} — ${username}` : name, () => void fill(id, pageUrl))
        )
      );
    } catch {
      if (!options.hidden) options.textContent = "Password Manager is not available.";
    }
  }

  async function fill(itemId: string, pageUrl: string) {
    if (!current(fields, pageUrl)) return;
    options.textContent = "Filling login…";
    try {
      const { credentials } = await sendRequest({
        type: "autofill:fill",
        pageUrl,
        itemId,
        fields: descriptors(fields),
      });
      if (!current(fields, pageUrl)) return;
      // Check again after username events: site code can replace or retype the password field.
      if (fields.username && credentials.username !== null)
        setValue(fields.username, credentials.username);
      if (!current(fields, pageUrl)) return;
      setValue(fields.password, credentials.password);
    } catch {
      options.textContent = "Login not filled. Reopen the menu to try again.";
      return;
    }
    options.textContent = "Login filled.";
    toggle.focus();
    if (canSubmit(fields.form)) {
      options.append(
        button("Submit login", () => {
          if (current(fields, pageUrl) && canSubmit(fields.form)) {
            HTMLFormElement.prototype.requestSubmit.call(fields.form);
          }
        })
      );
    }
  }

  fields.form.after(host);
  return host;
}

function refresh() {
  const detected = new Map(detectLoginForms(document).map((fields) => [fields.form, fields]));
  for (const [form, menu] of menus) {
    const fields = detected.get(form);
    if (!fields || !sameFields(fields, menu.fields) || !menu.host.isConnected) {
      menu.host.remove();
      menus.delete(form);
    }
  }
  for (const fields of detected.values()) {
    if (!menus.has(fields.form)) menus.set(fields.form, { fields, host: mount(fields) });
  }
}

function refreshBadge(event?: Event) {
  if (event && !event.isTrusted) return;
  void sendRequest({ type: "autofill:matches", pageUrl: location.href, fields: null }).catch(
    () => {}
  );
}

if (window === window.top) {
  const observer = new MutationObserver(refresh);
  observer.observe(document, {
    childList: true,
    subtree: true,
    attributes: true,
    attributeFilter: [
      "type",
      "name",
      "id",
      "form",
      "autocomplete",
      "disabled",
      "readonly",
      "hidden",
      "inert",
      "class",
      "style",
    ],
  });
  refresh();
  refreshBadge();
  window.addEventListener("focus", refreshBadge);
  window.addEventListener("popstate", refreshBadge);
}
