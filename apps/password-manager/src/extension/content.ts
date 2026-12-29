import { safeParse } from "valibot";
import { sendRequest } from "$lib/extension/client";
import {
  isExtensionPageSender,
  PageActionSchema,
  type ResponsePayload,
  SaveOfferLifetimeMs,
  TabInvalidationSchema,
} from "$lib/extension/protocol";
import {
  defaultPasswordLength,
  GeneratorLengthKey,
  generatePassword,
} from "$lib/vault/secrets/generate-password";
import { detectLoginForms, type LoginForm } from "./login-form";

const menus = new Map<
  HTMLFormElement,
  {
    fields: LoginForm;
    host: HTMLElement;
    open: () => void;
    close: () => void;
    position: () => void;
  }
>();
const generatorMenus = new Map<
  HTMLInputElement,
  { host: HTMLElement; close: () => void; position: () => void }
>();
const generatedFields = new WeakMap<
  HTMLInputElement,
  { form: HTMLFormElement; revision: number }
>();
const sheet = new CSSStyleSheet();
sheet.replaceSync(`
  :host { all: initial; display: block; }
  section { color-scheme: light dark; display: inline-grid; gap: .35rem; padding: .5rem;
    border: 1px solid ButtonText; border-radius: .4rem; background: Canvas;
    color: CanvasText; font: 14px system-ui, sans-serif; }
  div:not([hidden]) { display: grid; gap: .35rem; }
  button, input, select { font: inherit; }
  button { cursor: pointer; }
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

function lockIcon(): SVGElement {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("fill", "none");
  svg.setAttribute("stroke", "currentColor");
  svg.setAttribute("stroke-width", "2");
  svg.setAttribute("stroke-linecap", "round");
  svg.setAttribute("stroke-linejoin", "round");
  const shackle = document.createElementNS("http://www.w3.org/2000/svg", "path");
  shackle.setAttribute("d", "M7 11V7a5 5 0 0 1 10 0v4");
  const body = document.createElementNS("http://www.w3.org/2000/svg", "rect");
  body.setAttribute("width", "18");
  body.setAttribute("height", "11");
  body.setAttribute("x", "3");
  body.setAttribute("y", "11");
  body.setAttribute("rx", "2");
  svg.append(shackle, body);
  return svg;
}

function iconButton(label: string, action: () => void): HTMLButtonElement {
  const element = button("", action);
  element.setAttribute("aria-label", label);
  element.title = label;
  element.append(lockIcon());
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

let closeSave: (discard?: boolean) => void = () => {};
let submitIntent: { form: HTMLFormElement; submitter?: HTMLElement } | undefined;

function noteSubmitIntent(event: MouseEvent | KeyboardEvent): void {
  if (!event.isTrusted || !(event.target instanceof Element)) return;
  const control = event.target.closest("button, input");
  if (
    !(control instanceof HTMLButtonElement || control instanceof HTMLInputElement) ||
    !control.form
  )
    return;
  if (event.type === "click" && control.type !== "submit" && control.type !== "image") return;
  if (event instanceof KeyboardEvent && (event.key !== "Enter" || event.repeat)) return;
  const intent = { form: control.form, submitter: event.type === "click" ? control : undefined };
  submitIntent = intent;
  // requestSubmit() also produces a trusted submit event. Require a recent real gesture on this form.
  setTimeout(() => {
    if (submitIntent === intent) submitIntent = undefined;
  }, 0);
}

function offerSave(event: SubmitEvent): void {
  const intent = submitIntent;
  if (
    !event.isTrusted ||
    !intent ||
    intent.form !== event.target ||
    (intent.submitter && intent.submitter !== event.submitter) ||
    !navigator.userActivation.isActive ||
    document.visibilityState !== "visible"
  )
    return;
  submitIntent = undefined;
  const fields =
    generatedLogin(event.target) ??
    detectLoginForms(document).find(({ form }) => form === event.target);
  if (!fields?.username?.name || !fields.password.name) return;
  const { username, password, form } = fields;
  if (
    !username.autocomplete.toLowerCase().split(/\s+/).includes("username") &&
    !/user|login|email/i.test(`${username.name} ${username.id}`)
  )
    return;
  const submitter = event.submitter;
  const target =
    submitter?.getAttribute("formtarget") ??
    form.getAttribute("target") ??
    document.querySelector("base[target]")?.getAttribute("target");
  const action = URL.parse(
    (submitter?.getAttribute("formaction") ?? form.getAttribute("action")) || location.href,
    document.baseURI
  );
  if (
    !/^https?:$/.test(location.protocol) ||
    action?.origin !== location.origin ||
    action.username ||
    action.password ||
    (target && target.toLowerCase() !== "_self") ||
    (submitter?.getAttribute("formmethod") ?? form.getAttribute("method"))?.toLowerCase() !==
      "post" ||
    !username.value.trim() ||
    !password.value
  )
    return;

  const pageUrl = location.href;
  const account = username.value;
  const revision = navigationRevision;
  const expiresAt = Date.now() + SaveOfferLifetimeMs;
  closeSave();
  void sendRequest({
    type: "autofill:saveOffer",
    pageUrl,
    actionUrl: action.href,
    fields: { username: describe(username), password: describe(password) },
    username: account,
    password: password.value,
  })
    .then(({ offer }) => {
      if (offer && revision === navigationRevision && location.href === pageUrl)
        showSave(pageUrl, account, offer, expiresAt);
    })
    .catch(() => {});
}

function showSave(
  pageUrl: string,
  account: string,
  offer: NonNullable<ResponsePayload<"autofill:saveOffer">["offer"]>,
  expiresAt: number
) {
  if (Date.now() >= expiresAt) return;
  closeSave();
  const host = document.createElement("of-password-manager-save");
  const root = host.attachShadow({ mode: "closed", delegatesFocus: true });
  root.adoptedStyleSheets = [sheet];
  const box = document.createElement("section");
  root.append(box);
  let token: string | undefined = offer.token;
  let closed = false;
  const timer = setTimeout(close, expiresAt - Date.now());
  function discard(value: string) {
    void sendRequest({ type: "autofill:saveDiscard", pageUrl, token: value }).catch(() => {});
  }
  function close(revoke = true) {
    closed = true;
    clearTimeout(timer);
    if (token && revoke) discard(token);
    token = undefined;
    host.remove();
    if (closeSave === close) closeSave = () => {};
  }
  closeSave = close;
  const title = document.createElement("strong");
  const update = offer.kind === "update";
  const actionLabel = { new: "Save login", update: "Update login" }[offer.kind];
  title.textContent = `Password Manager — ${actionLabel}`;
  const accountLabel = document.createElement("span");
  accountLabel.textContent = `${location.origin} — ${account}`;
  box.append(title, accountLabel);
  const name = document.createElement("input");
  name.maxLength = 256;
  name.value = location.hostname;
  const folder = document.createElement("select");
  if (offer.kind === "new") {
    const nameLabel = document.createElement("label");
    const folderLabel = document.createElement("label");
    nameLabel.append("Item name ", name);
    folderLabel.append("Folder ", folder);
    folder.add(new Option("No folder", ""));
    for (const entry of offer.folders) folder.add(new Option(entry.name, entry.id));
    box.append(nameLabel, folderLabel);
  }
  const confirm = button(actionLabel, () => {
    if (closed || !host.isConnected || location.href !== pageUrl || !token) return close();
    if (!update && !name.value.trim()) return name.focus();
    const acceptedToken = token;
    token = undefined;
    box.textContent = "Saving…";
    void sendRequest({
      type: "autofill:saveConfirm",
      pageUrl,
      token: acceptedToken,
      choice: update ? null : { name: name.value.trim(), folderId: folder.value || null },
    }).then(
      () => finish(update ? "Login updated." : "Login saved."),
      () => finish("Save could not be confirmed. Check the vault before trying again.")
    );
  });
  function finish(message: string) {
    if (closed || location.href !== pageUrl) return close();
    box.setAttribute("role", "status");
    box.textContent = message;
    setTimeout(close, 3000);
  }
  box.append(confirm, button("Not now", close));
  document.documentElement.append(host);
}

const fillSheet = new CSSStyleSheet();
fillSheet.replaceSync(`
  :host { position: fixed; z-index: 2147483647; color-scheme: light dark; }
  button { font: inherit; cursor: pointer; }
  .toggle { display: grid; place-items: center; width: 20px; height: 20px; padding: 0;
    border: 1px solid ButtonText; border-radius: 4px; background: ButtonFace; color: ButtonText; }
  .toggle svg { display: block; width: 14px; height: 14px; }
  .options { position: absolute; right: 0; min-width: 10rem; width: max-content;
    max-width: min(18rem, 90vw); max-height: 45vh; overflow: auto; padding: .4rem;
    border: 1px solid ButtonText; border-radius: .4rem; background: Canvas;
    color: CanvasText; font: 14px system-ui, sans-serif; }
  .options:not([hidden]) { display: grid; gap: .25rem; }
  .options.above { bottom: 100%; }
  .options.from-left { left: 0; right: auto; }
`);

function mount(fields: LoginForm) {
  const host = document.createElement("of-password-manager-fill");
  const root = host.attachShadow({ mode: "closed", delegatesFocus: true });
  root.adoptedStyleSheets = [fillSheet];
  const options = document.createElement("div");
  options.className = "options";
  options.hidden = true;
  let menuRevision = 0;
  const toggle = iconButton("Password Manager", () => {
    if (options.hidden) open();
    else close();
  });
  function close() {
    menuRevision++;
    options.hidden = true;
    toggle.setAttribute("aria-expanded", "false");
    options.replaceChildren();
  }
  function open() {
    options.hidden = false;
    toggle.setAttribute("aria-expanded", "true");
    toggle.focus();
    void showMatches();
  }
  toggle.className = "toggle";
  toggle.setAttribute("aria-expanded", "false");
  root.append(toggle, options);
  root.addEventListener("keydown", (event) => {
    if (event instanceof KeyboardEvent && event.key === "Escape" && !options.hidden) {
      event.stopPropagation();
      close();
      toggle.focus();
    }
  });

  function position() {
    positionOver(host, options, fields.password);
  }

  async function showMatches() {
    const pageUrl = location.href;
    const revision = ++menuRevision;
    options.textContent = "Checking for logins…";
    try {
      const result = await sendRequest({
        type: "autofill:matches",
        pageUrl,
        fields: descriptors(fields),
      });
      if (revision !== menuRevision || !current(fields, pageUrl) || options.hidden) return;
      if (result.locked) {
        options.replaceChildren(
          button("Unlock vault", () => {
            if (!current(fields, pageUrl)) return;
            void sendRequest({ type: "autofill:openUnlock", pageUrl }).then(
              () => {
                if (revision === menuRevision) close();
              },
              () => {
                if (revision === menuRevision)
                  options.textContent = "Open Password Manager from the browser toolbar to unlock.";
              }
            );
          })
        );
        return;
      }
      if (!result.items.length) {
        options.textContent = "No matching logins.";
        return;
      }
      options.replaceChildren(
        ...result.items.map(({ id, name, username }) =>
          button(
            username ? `${name} — ${username}` : name,
            () => void fill(id, pageUrl, result.generation)
          )
        )
      );
    } catch {
      if (revision === menuRevision && !options.hidden)
        options.textContent = "Password Manager is not available.";
    }
  }

  async function fill(itemId: string, pageUrl: string, generation: string) {
    if (!current(fields, pageUrl)) return;
    const revision = menuRevision;
    options.textContent = "Filling login…";
    try {
      if (!(await fillLogin(fields, itemId, pageUrl, generation)) || revision !== menuRevision)
        return;
    } catch {
      if (revision !== menuRevision) return;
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
  return { fields, host, open, close, position };
}

function positionOver(host: HTMLElement, options: HTMLElement, field: HTMLInputElement): void {
  const { top, bottom, right } = field.getBoundingClientRect();
  const left = Math.round(right - 24);
  const y = Math.round((top + bottom - 20) / 2);
  options.classList.toggle("above", bottom > window.innerHeight * 0.55);
  options.classList.toggle("from-left", left < 180);
  if (host.style.left !== `${left}px`) host.style.left = `${left}px`;
  if (host.style.top !== `${y}px`) host.style.top = `${y}px`;
}

function positionMenus() {
  for (const menu of menus.values()) menu.position();
  for (const menu of generatorMenus.values()) menu.position();
}

const resizeObserver = new ResizeObserver(positionMenus);

function refresh() {
  const detected = new Map(detectLoginForms(document).map((fields) => [fields.form, fields]));
  for (const [form, menu] of menus) {
    const fields = detected.get(form);
    if (!fields || !sameFields(fields, menu.fields) || !menu.host.isConnected) {
      resizeObserver.unobserve(menu.fields.password);
      menu.host.remove();
      menus.delete(form);
    }
  }
  for (const fields of detected.values()) {
    if (!menus.has(fields.form)) {
      menus.set(fields.form, mount(fields));
      resizeObserver.observe(fields.password);
    }
  }
  const generatorFields = new Map<HTMLInputElement, HTMLFormElement>();
  for (const form of document.forms) {
    const [field] = newPasswordFields(form);
    if (field) generatorFields.set(field, form);
  }
  for (const [field, menu] of generatorMenus) {
    if (generatorFields.has(field) && menu.host.isConnected) continue;
    resizeObserver.unobserve(field);
    menu.host.remove();
    generatorMenus.delete(field);
  }
  for (const [field, form] of generatorFields) {
    if (generatorMenus.has(field)) continue;
    generatorMenus.set(field, mountGenerator(field, form));
    resizeObserver.observe(field);
  }
  positionMenus();
}

let navigationRevision = 0;

async function fillLogin(
  fields: LoginForm,
  itemId: string,
  pageUrl: string,
  generation: string,
  quick?: true
) {
  if (!current(fields, pageUrl) || document.visibilityState !== "visible") return false;
  const revision = navigationRevision;
  const { credentials } = await sendRequest({
    type: "autofill:fill",
    pageUrl,
    itemId,
    generation,
    fields: descriptors(fields),
    ...(quick && { quick }),
  });
  if (
    revision !== navigationRevision ||
    !current(fields, pageUrl) ||
    document.visibilityState !== "visible"
  )
    return false;
  // Site code can replace or retype fields during the username event.
  if (fields.username && credentials.username !== null)
    setValue(fields.username, credentials.username);
  if (
    revision !== navigationRevision ||
    !current(fields, pageUrl) ||
    document.visibilityState !== "visible"
  )
    return false;
  setValue(fields.password, credentials.password);
  return true;
}

let contextField: HTMLInputElement | null = null;
function generatorField(target: unknown): HTMLInputElement | null {
  return target instanceof HTMLInputElement &&
    ["text", "password", "search"].includes(target.type) &&
    target.isConnected &&
    !target.matches(":disabled") &&
    !target.readOnly &&
    !target.closest("[inert]") &&
    target.checkVisibility({ visibilityProperty: true, opacityProperty: true })
    ? target
    : null;
}

function newPasswordFields(form: HTMLFormElement) {
  return Array.from(form.elements).filter(
    (field): field is HTMLInputElement =>
      field instanceof HTMLInputElement &&
      field.type === "password" &&
      field.matches('[autocomplete~="new-password" i]') &&
      generatorField(field) !== null
  );
}

function generatedLogin(form: EventTarget | null): LoginForm | undefined {
  if (!(form instanceof HTMLFormElement)) return undefined;
  const [password, ...confirmation] = newPasswordFields(form);
  const generated = password && generatedFields.get(password);
  if (
    !generated ||
    generated.form !== form ||
    generated.revision !== navigationRevision ||
    confirmation.some((field) => field.value !== password.value)
  )
    return undefined;
  const username = Array.from(form.elements).find(
    (field): field is HTMLInputElement =>
      field instanceof HTMLInputElement &&
      ["text", "email", "tel"].includes(field.type) &&
      field.matches('[autocomplete~="username" i]') &&
      !field.matches(":disabled, [readonly]") &&
      !field.closest("[hidden], [inert]") &&
      field.checkVisibility({ visibilityProperty: true, opacityProperty: true })
  );
  return username ? { form, username, password } : undefined;
}

function mountGenerator(field: HTMLInputElement, form: HTMLFormElement) {
  const host = document.createElement("of-password-manager-generator");
  const root = host.attachShadow({ mode: "closed", delegatesFocus: true });
  root.adoptedStyleSheets = [fillSheet];
  const options = document.createElement("div");
  options.className = "options";
  options.hidden = true;
  let menuRevision = 0;
  const toggle = iconButton("Generate password", () => {
    if (options.hidden) open();
    else close();
  });
  toggle.className = "toggle";
  toggle.setAttribute("aria-expanded", "false");
  function close() {
    menuRevision++;
    options.hidden = true;
    toggle.setAttribute("aria-expanded", "false");
    options.replaceChildren();
  }
  function open() {
    options.hidden = false;
    toggle.setAttribute("aria-expanded", "true");
    toggle.focus();
    const pageUrl = location.href;
    const navigation = navigationRevision;
    const revision = ++menuRevision;
    options.textContent = "Generating password…";
    void generateForField(
      field,
      pageUrl,
      () =>
        revision === menuRevision &&
        !options.hidden &&
        field.isConnected &&
        field.form === form &&
        newPasswordFields(form)[0] === field
    ).then(
      (filled) => {
        if (revision !== menuRevision) return;
        if (filled) generatedFields.set(field, { form, revision: navigation });
        options.textContent = filled
          ? "Password filled."
          : "Password not filled. Check the field and generator length.";
      },
      () => {
        if (revision === menuRevision)
          options.textContent = "Password generation is not available.";
      }
    );
  }
  root.append(toggle, options);
  root.addEventListener("keydown", (event) => {
    if (event instanceof KeyboardEvent && event.key === "Escape" && !options.hidden) {
      event.stopPropagation();
      close();
      toggle.focus();
    }
  });
  field.form.after(host);
  return { host, close, position: () => positionOver(host, options, field) };
}

async function generateForField(
  field: HTMLInputElement,
  pageUrl: string,
  isCurrent: () => boolean
) {
  const { [GeneratorLengthKey]: length } = await chrome.storage.local.get(GeneratorLengthKey);
  if (
    location.href !== pageUrl ||
    document.visibilityState !== "visible" ||
    !generatorField(field) ||
    !isCurrent()
  )
    return false;
  const password = generatePassword(typeof length === "number" ? length : defaultPasswordLength);
  if (field.maxLength >= 0 && password.length > field.maxLength) return false;
  setValue(field, password);
  return true;
}

async function generateInto(target: "focused" | "context", pageUrl: string) {
  const field = generatorField(target === "context" ? contextField : document.activeElement);
  if (!field) return false;
  return generateForField(field, pageUrl, () => {
    if (field !== (target === "context" ? contextField : document.activeElement)) return false;
    if (target === "context") contextField = null;
    return true;
  });
}

async function pageAction(message: unknown) {
  const parsed = safeParse(PageActionSchema, message);
  if (
    !parsed.success ||
    parsed.output.pageUrl !== location.href ||
    document.visibilityState !== "visible"
  )
    return false;
  const action = parsed.output;
  if (action.type === "page:generate") return generateInto(action.target, action.pageUrl);
  const forms = detectLoginForms(document);
  const fields =
    forms.find(({ form }) => form.contains(document.activeElement)) ??
    (forms.length === 1 ? forms[0] : undefined);
  if (!fields) return false;
  if (action.type === "page:fill")
    return fillLogin(fields, action.itemId, action.pageUrl, action.generation, true);
  refresh();
  menus.get(fields.form)?.open();
  return true;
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
  window.addEventListener("scroll", positionMenus, { capture: true, passive: true });
  window.addEventListener("resize", positionMenus);
  window.addEventListener(
    "pointerdown",
    (event) => {
      for (const menu of [...menus.values(), ...generatorMenus.values()]) {
        if (event.target !== menu.host) menu.close();
      }
    },
    true
  );
  window.addEventListener("click", noteSubmitIntent, true);
  window.addEventListener("keydown", noteSubmitIntent, true);
  window.addEventListener("submit", offerSave, true);
  window.addEventListener(
    "input",
    (event) => {
      if (event.target instanceof HTMLInputElement) generatedFields.delete(event.target);
    },
    true
  );
  chrome.runtime.onMessage.addListener((message, sender, respond) => {
    if (sender.id !== chrome.runtime.id || !isExtensionPageSender(sender, chrome.runtime.id))
      return;
    if (safeParse(TabInvalidationSchema, message).success) {
      navigationRevision++;
      closeSave();
      for (const menu of menus.values()) menu.close();
      for (const menu of generatorMenus.values()) menu.close();
      return;
    }
    void pageAction(message).then(respond, () => respond(false));
    return true;
  });
  window.addEventListener(
    "contextmenu",
    (event) => {
      if (event.isTrusted) contextField = generatorField(event.target);
    },
    true
  );
  window.addEventListener("pagehide", () => {
    navigationRevision++;
    contextField = null;
    closeSave(false);
  });
  // Chrome's Navigation API also reports same-document pushState and replaceState.
  (window as Window & { navigation?: EventTarget }).navigation?.addEventListener(
    "navigate",
    (event) => {
      if (event.isTrusted) {
        navigationRevision++;
        contextField = null;
        closeSave(false);
      }
    }
  );
  const timing = performance.getEntriesByType("navigation")[0] as
    | PerformanceNavigationTiming
    | undefined;
  // Navigation Timing hides the redirect count when the chain crosses origins.
  if (timing?.redirectCount === 1) {
    const pageUrl = location.href;
    const revision = navigationRevision;
    void sendRequest({ type: "autofill:saveResume", pageUrl })
      .then(({ resumed }) => {
        if (resumed && revision === navigationRevision && location.href === pageUrl)
          showSave(pageUrl, resumed.username, resumed.offer, resumed.expiresAt);
      })
      .catch(() => {});
  }
  window.addEventListener("focus", refreshBadge);
  window.addEventListener("popstate", refreshBadge);
}
