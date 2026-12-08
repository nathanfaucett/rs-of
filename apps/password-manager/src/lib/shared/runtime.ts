/** True when the app runs as an extension page (popup, options, or tab). */
export const isExtension =
  typeof location !== "undefined" &&
  (location.protocol === "chrome-extension:" || location.protocol === "moz-extension:");
