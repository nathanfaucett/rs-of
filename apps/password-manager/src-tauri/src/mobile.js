window.updateAutofill = (revision, encrypted) =>
  window.__TAURI_INTERNALS__.invoke("update_autofill", { revision, encrypted });
