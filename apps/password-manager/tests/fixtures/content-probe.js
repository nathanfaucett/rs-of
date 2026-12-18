// A content-script-style sender for the extension acceptance suite. The suite
// registers this file as a content script of a copy of the built extension, so
// a fixture page can prove that its request reaches the background worker.
// It writes the worker's answer into the page DOM, where the test reads it.
chrome.runtime.sendMessage({ type: "session:status" }, (response) => {
  const answer = {
    response: response === undefined ? null : response,
    failure: chrome.runtime.lastError?.message ?? null,
  };
  document.documentElement.setAttribute("data-content-probe", JSON.stringify(answer));
});
