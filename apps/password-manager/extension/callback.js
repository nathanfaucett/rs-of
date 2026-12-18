const callback = location.href;
history.replaceState(null, "", location.pathname);
const status = document.querySelector("[role=status]");
chrome.runtime.sendMessage({ type: "sync:callback", url: callback }).then(
  (response) => {
    status.textContent =
      response?.type === "sync:callback"
        ? "Signed in. You can close this tab."
        : "Could not complete sign-in. Start again from Password Manager Settings.";
  },
  () => {
    status.textContent = "Could not reach Password Manager. Try again from Settings.";
  }
);
