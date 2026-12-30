const appIdPattern = /^[a-z0-9-]+$/;
const partPattern = /^[A-Za-z0-9](?:[A-Za-z0-9_-]*[A-Za-z0-9])?$/;

/** An app ID never contains `.`, so the first `.` of a name always ends it. */
export function checkAppId(id: string): string {
  if (typeof id !== "string" || !appIdPattern.test(id))
    throw new Error("An app ID contains only lowercase letters, digits, and hyphens");
  return id;
}

/** `<app ID>.<purpose>[.<key>]`, for every name that shares an origin with other apps. */
export function appName(id: string, purpose: string, key?: string): string {
  const parts = key === undefined ? [purpose] : [purpose, key];
  if (!parts.every((part) => typeof part === "string" && partPattern.test(part)))
    throw new Error("Invalid app data name");
  return [checkAppId(id), ...parts].join(".");
}
