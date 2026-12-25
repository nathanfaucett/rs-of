// Report only refusal flags. Never copy a worker answer into the page.
const fields = {
  username: null,
  password: { type: "password", id: "password", name: "password", autocomplete: "" },
};
const itemId = "00000000-0000-4000-8000-000000000000";
void Promise.all([
  Promise.resolve()
    .then(() => chrome.storage.session.get("vault-unlock"))
    .then(
      () => false,
      () => true
    ),
  chrome.runtime.sendMessage({ type: "session:status" }),
  chrome.runtime.sendMessage({ type: "sync:status" }),
  chrome.runtime.sendMessage({ type: "sync:signout" }),
  chrome.runtime.sendMessage({
    type: "autofill:matches",
    pageUrl: `${location.origin}/elsewhere`,
    fields,
  }),
  chrome.runtime.sendMessage({ type: "autofill:fill", pageUrl: location.href, itemId, fields }),
  chrome.runtime.sendMessage({ type: "autofill:matches", pageUrl: location.href, fields }),
  chrome.runtime.sendMessage({
    type: "autofill:saveOffer",
    pageUrl: `https://example.invalid${location.pathname}`,
    fields: {
      ...fields,
      username: { type: "text", id: "user", name: "user", autocomplete: "username" },
    },
    username: "fixture-user",
    password: "fixture-password",
  }),
]).then((answers) => {
  const [sessionStorageRefused, ...messages] = answers;
  const [status, syncStatus, signout, wrongUrl, unknownItem, matches, wrongOrigin] =
    /** @type {{ok?: boolean, type?: string, locked?: boolean, items?: unknown[]}[]} */ (messages);
  document.documentElement.setAttribute(
    "data-content-probe",
    JSON.stringify({
      sessionStorageRefused,
      statusRefused: status?.ok === false,
      syncRefused: syncStatus?.ok === false && signout?.ok === false,
      wrongUrlRefused: wrongUrl?.ok === false,
      wrongOriginRefused: wrongOrigin?.ok === false,
      unknownItemRefused: unknownItem?.ok === false,
      valid:
        matches?.type === "autofill:matches" &&
        matches.locked === false &&
        matches.items?.length === 0,
    })
  );
});
