// Report only refusal flags. Never copy a worker answer into the page.
const fields = {
  username: null,
  password: { type: "password", id: "password", name: "password", autocomplete: "" },
};
const itemId = "00000000-0000-4000-8000-000000000000";
void Promise.all([
  chrome.runtime.sendMessage({ type: "session:status" }),
  chrome.runtime.sendMessage({
    type: "autofill:matches",
    pageUrl: `${location.origin}/elsewhere`,
    fields,
  }),
  chrome.runtime.sendMessage({ type: "autofill:fill", pageUrl: location.href, itemId, fields }),
  chrome.runtime.sendMessage({ type: "autofill:matches", pageUrl: location.href, fields }),
]).then((answers) => {
  const [status, wrongUrl, unknownItem, matches] =
    /** @type {{ok?: boolean, type?: string, locked?: boolean, items?: unknown[]}[]} */ (answers);
  document.documentElement.setAttribute(
    "data-content-probe",
    JSON.stringify({
      statusRefused: status?.ok === false,
      wrongUrlRefused: wrongUrl?.ok === false,
      unknownItemRefused: unknownItem?.ok === false,
      valid:
        matches?.type === "autofill:matches" &&
        matches.locked === false &&
        matches.items?.length === 0,
    })
  );
});
